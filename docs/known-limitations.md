# Known Limitations (v1.4)

This document records the accepted limitations of Clorraine v1.0 through v1.4. It is deliberately short: a new
accepted limitation must be added here and to the production-readiness ambiguity register before
release.

## 1. AddressSanitizer child programs need a non-PIE link in the SDK image

The SDK image's GCC 12 AddressSanitizer runtime intermittently fails at startup for PIE
executables. `make asan` handles this automatically: it installs a temporary `cc` wrapper that
appends `-no-pie` to every AddressSanitizer child link, so the suites run without manual flags.
A direct AddressSanitizer build of a compiler-generated program outside `make asan` must pass
`-no-pie` if it hits the startup failure. This is a build-environment requirement, not a language
or code-generation defect.

## 2. Exec worker tasks have no DOS process context

A task created by `std.amiga.exec.createTask` is a plain Kickstart 1.3 Exec
task, not a DOS process. Its entry must use only arithmetic, module-level
scalars, and `reportTaskResult`; it must not call DOS, Intuition, `std.io`,
allocate, drop an owning value, or block. Use a message port plus a DOS process
for work that needs those services; the language has no process wrapper in v1.
The compiler cannot enforce this convention, so it is audited and documented in
`spec/appendix-stdlib.md` §13.1.

## 3. Advanced Workbench services use licensed media

The advanced and optional-tier gates install the licensed Amiga Forever
Workbench media from the local `~/amiga` tree. No media or decrypted ROM is
committed. The gates are headless and use private Xvfb displays; they still
need the media present on the machine running `make verify`.

The Bundle 9 services are runtime-proven at these baselines:

| Service | Baseline | Runtime proof |
|---|---|---|
| Commodities | A600/KS2.05 | Broker open, duplicate rejection, close, reopen |
| Locale | A600/KS2.05 | Default locale language, country, GMT, format |
| ARexx | A600/KS2.05 | Typed message create/send/receive/reply/reclaim |
| Clipboard | A600/KS2.05 and A1200/KS3.1 | Whole-clip write and `CMD_UPDATE`; IFF read of part of a clip, exactly the clip, and a larger buffer, each followed by a write that returns (both baselines); a refused raw write, a read on the empty unit, and an IFF write that returns (A1200); a raw clip refused and a clear that reads back the empty FTXT clip (both baselines); text written and read through the `FTXT`/`CHRS` helpers, padded, cut, empty, after a `FONS` chunk, and refused for a non-text clip (A1200) |
| Serial/parallel/printer | A600/KS2.05 | Typed open and close; data paths are impl-tested |
| Nonvolatile | A600/KS3.1 | 23-byte store/get/delete round-trip; a 23-byte store of a 30-byte array reads back zero padding |

## 4. Optional-service limits

These are deliberate boundaries, not hidden gaps:

- **BOOPSI** uses the native Intuition `strgclass` (2.0+); the runtime gate
  runs on A1200/KS3.0. `colorwheel.gadget` is not wrapped. Its `WHEEL_Hue`,
  `WHEEL_Saturation`, and `WHEEL_HSB` values are 32-bit fractions of a full
  turn and full saturation: a test-only probe on the same gate reads a quarter
  turn at three-quarter saturation back exactly, and a small integer such as
  42 reads back as 0, which is why earlier probes that set small values saw
  no round trip.
- **Clipboard** writes accept only one IFF `FORM`; other data, including
  `CAT` and `LIST` clips, returns false and writes nothing. (The 2.04 and 3.1
  devices discard raw data on an empty unit and store it padded to eight bytes
  once a clip exists.) Text is a
  `FORM … FTXT` with a `CHRS` chunk: `clipboardWriteText` builds it and
  `clipboardReadText` returns the first `CHRS` chunk's bytes, with no
  character-set conversion. `clipboardClear` writes the empty text clip (`FORM`, size
  4, `FTXT`).
- **Clipboard** handles open their unit only for each write or read. On the
  2.04 and 3.1 `clipboard.device`, a read that returns no data, or one that
  starts at or past the end of a clip, holds off every later write on the unit
  until all of its openers have closed it, so `clipboardRead` issues one read
  from the start of the clip and never a further read past its end. While
  another program keeps the unit open, a read of an empty unit, or of a clip
  that is not an IFF form (those devices' reads return no data for it), still
  holds off writes until that program closes the unit. `clipboardReadText`
  reads only within the size a clip's `FORM` declares; a clip another program
  left with a declared size larger than its data can make it issue one read at
  the clip's end, which holds off writes the same way. Each operation may load `clipboard.device` from `DEVS:` again after a
  low-memory expunge; on a floppy-only system that can show a volume
  requester. The 3.1.4 and later device (45.x) is untested.
- **Serial and parallel I/O** are typed and bounded, but the runtime gate proves
  open/close only; their data paths are implementation-tested. **Printer**
  proves open/close only and does not claim output or a `PRD_RAWWRITE` result
  because no driver/prefs sink is configured.
- **Datatypes** proves the V40 object opens and parses the 320x200x4 ILBM
  (width, height, depth, colors). The licensed 3.1 picture.datatype's
  `DTM_DRAW` leaves the window unchanged, so `drawDTObject` lays the picture
  out for the window's screen (remapping it to that screen's colours) and
  blits the resulting bitmap; the A1200/KS3.1 gate checks the drawn picture in
  the capture. On a 16-colour custom screen with the default palette the remap
  uses few of its colours. The layout takes pens on the screen, so a drawn
  picture keeps its window open until the picture is disposed. A custom
  screen that closes first releases the picture (and that window) before it
  closes; drawing that picture again returns false, so open it again to draw
  it on another screen. A draw whose layout fails releases the picture the
  same way; open it again to retry. The A1200/KS3.1 gate's `dt-order` probe checks this
  order. The licensed 3.1
  `ilbm.datatype` leaves `PDTA_NumColors` at zero, so the shim falls back to
  `1 << depth`; the gate cannot distinguish a 16-color palette from the
  depth-derived fallback. `GetDTAttrsA` writes through a `ULONG` slot even
  though the attribute is documented as a `UWORD` value; a `UWORD` destination
  corrupts the adjacent stack on this class.
- **Network** proves a TCP echo through `tcpEcho`. The typed split
  `openSocket`/`connectSocket`/`sendSocket` path is compile- and impl-tested and
  forwards caller data, but the FS-UAE emulated library's split descriptor path
  did not reach the host peer in probes. Real hardware needs a third-party
  TCP/IP stack. `std.amiga.bsdsocket` is GCC-only: vbcc cannot parse the NDK
  socket headers, so the socket half of the shim is omitted from vbcc builds.
- **AmigaGuide** is a 3.0+ disk library; the runtime gate runs on A1200/KS3.1.
  It compiles under both m68k GCC and vbcc.
- **Nonvolatile** uses an `nv_location` file pointing at `CNEXT:nonvolatile`.
  `StoreNV` length is in ten-byte units, so a 23-byte payload reads back as a
  padded 30-byte record; the padding is zero, stored from a copy. The licensed
  `nonvolatile.library` 40 returns from `DeleteNV` with register D2 changed;
  GCC builds keep D2 safe across the call, vbcc builds do not.
- **ARexx** copies the extension and host strings for the packet lifetime and
  deletes each owned argument string directly; it does not call
  `ClearRexxMsg`, which crashed after the reply on the licensed 2.05 library.
  The reply port must stay open until the reply is reclaimed. A received
  command the program replies to, drops, or deletes reports RC 0; that
  result is pinned in the runtime's source only, not proven on a target.
- **ASL** save mode is `ASLFR_Flags1 = FRF_DOSAVEMODE`, which asl.library
  takes from 2.04 on. No gate opens a save requester, so save mode is not
  proven on a target.
- **Commodities and serial**: a broker is activated once it is built, and
  `openSerial` applies the requested baud rate after `OpenDevice`. Both are
  pinned in the runtime's source only, not proven on a target: the A600 gate
  checks that a broker opens, rejects a duplicate, and reopens, which an
  inactive broker does too, and `SDCMD_SETPARAMS` succeeds whatever baud is
  set.
- **AppWindow**: remove it before its window closes, as the spec requires.
  As a safety net the runtime keeps the window open until the AppWindow is
  removed, so a window closed first really closes after the removal; that
  order is pinned in the runtime's source only, and the A1200 Workbench gate
  registers an AppWindow but does not close its window first.
- **m68k shim memory safety** cannot use host AddressSanitizer. The optional
  shim is reviewed statically, with host record models and m68k runtime gates;
  `make asan` does not instrument the new m68k-only code.

## 5. RTG is Picasso96 on UAEGFX and emulated Picasso IV

`std.amiga.picasso96` is a 24- or 32-bit truecolor PC-RTG surface for
Picasso96 2.0. Two gates prove it: A1200/KS3.1 with FS-UAE’s `uaegfx` card
(32-bit true alpha) and A4000/KS3.1 with the emulated Picasso IV Zorro III
card (24-bit truecolor, the format the real card exposes). It is not a generic
RTG abstraction: CyberGraphX/CGX4, physical Picasso II/IV or CyberVision
drivers, PIP/video overlay, CLUT palette editing, hardware sprites, and RTG
text/font rendering are out of scope. CGX4 is explicitly dropped as a product
row because it is commercial, end-of-life, and requires media that is not part
of this project. Both gates check a PPM capture rather than a native CSCR,
because an RTG screen is chunky/truecolor. The P96 archive is user-provided
and verified by SHA-256; it is not committed. The emulated Picasso IV gate
also needs the user-provided 7.4 flash ROM (SHA-1 verified, not committed) and
attaches the supplied monitor settings to the board before the monitor starts.
The bitmap fill uses a bounded pixel loop because `p96RectFill` did not
round-trip pure blue on a user-private bitmap in the spike; screen fills still
use `p96RectFill`.

## 6. C names: source names, runtime symbols, and generated helpers

### Source names: locals, parameters, fields, and captures

A Clorraine identifier can be a C keyword (`int`, `restrict`, `_Bool`), an
identifier C reserves for the implementation (`__LINE__`, `_Pragma`, any name
that starts with `__` or with `_` and a capital letter), or a name that the
emitted unit's headers and runtime define or declare (`NULL`, `EOF`, `errno`,
`memcpy`, `MEMF_CHIP`, `SysBase`, `textPen`, `FreeString`). The emitter writes
such a local, parameter, struct field, or captured binding with a stable `_0`
suffix: `int` becomes `int_0`, `EOF` becomes `EOF_0`, and `EOF_2` (whose root
is escaped) becomes `EOF_2_0`. Every other name keeps its source spelling, and
a shadowed or duplicate local still takes the `_1`, `_2`, … counter, which
steps over header names. This replaces the old `cl_` prefix for keywords, so a
keyword local that used to be `cl_int` is now `int_0`. Compiler-generated
locals (`__cl_tmp0`, `__env`, `__cl_ret`, the generated owners
`__cl_owned<N>`) keep their spellings; a source local spelled like one of them
is escaped like any reserved name. A field is spelled the same way at its
definition and at every access, including raw-pointer reads, `offsetof`, and
drops; the members of the runtime's own structs (a view's `ptr` and `len`, a
callable's `fn` and `env`) are in no escape class and keep their spelling.

An enum constant is not a C macro. Each use of `Enum.Member` is emitted as its
folded value in parentheses (`INT.MAX` is `(1)`), so a constant spelled like a
header macro (`enum INT { MAX }` against `INT_MAX`), a local (`Color_Red`
beside `enum Color { Red }`), or another enum's constant (`enum A_B { C }`
beside `enum A { B_C }`) no longer collides. The emitted C keeps each enum's
`typedef` but no longer names its constants.

The header and runtime names are a committed list,
`compiler/cbackend/src/codegen/c_names.txt`, built into `clc` so emission does not
depend on the build machine. It holds every macro, typedef, function, object,
and enumerator that the whole emitted unit sees on each leg the project builds:
host glibc, MinGW-w64, the SDK's m68k GCC with libnix 2.0 and 1.3 and the NDK,
the freestanding profile, vbcc's target headers, and the rc24 toolchain's GCC.
Each GCC leg is read at the debug, release, and size optimization levels. The
host glibc names include the functions glibc declares only under
`_FORTIFY_SOURCE` (`realpath`, `ptsname_r`), which Ubuntu's GCC enables by
default from `-O1` and the SDK image's Debian GCC does not; a separate host
leg reads the unit with `_FORTIFY_SOURCE=3` so `make check` sees them too. A
test re-reads every available leg and fails, naming each missing name, when a
header or shim change adds one.

An `ffi` declaration names its C function directly, so a name the target's
headers define as a macro would expand the emitted prototype: on the Amiga
profiles every exec, graphics, intuition, layers, and diskfont library call
(`AvailMem`, `Wait`, `Text`) is such a macro through the inline `proto/*.h`
headers the runtime includes, and so are constants such as `MEMF_ANY`; on
host, `EOF`, `NULL`, and `INT_MAX` are. dos.library calls (`Open`, `Write`,
`Delay`) are not. The checker rejects that binding at its declaration with
`E11101 duplicate declaration of '{name}' in module '{module}'` and a help
that names the macro. The macros of both kinds are a second committed list,
`compiler/cbackend/src/codegen/c_macros.txt`, read from each leg's `-dM` report of the
emitted unit and tagged with the profiles whose legs define each name; a
binding is rejected only for those profiles, so a host program may still bind
`Wait`. An object-like macro that only renames a function the same leg
declares (`#define popen _popen` on MinGW-w64) is left out, so a binding of
its name still reaches that function; one that names a `__*_va` varargs stub
is kept. A test re-derives the list from the SDK image's legs and fails on a
missing or a stale entry. The rc24 toolchain's headers define 40 names the
SDK's do not (`FOPEN_MAX`, `NAME_MAX`, `__align_down`); those entries carry
`:rc24` on their profile, and the rc24 case checks them both ways on a host
with `CLORRAINE_RC24_ROOT` set.

A function named like a typedef, an object, or an enumerator the unit's
headers declare (`size_t`, `FILE`, `div_t` on host; `CONST_STRPTR` on the
Amiga profiles) redeclares it as a different kind of symbol, and a
prototype of a GCC built-in function the headers do not declare (`sqrt`,
`__builtin_expect`) with another type fails
`-Werror=builtin-declaration-mismatch`. The checker rejects both with
`E11101` and a help that names the cause; a binding with GCC's own type
(`func sqrt(x: f64): f64;` on host) builds and is accepted. Both are
committed lists derived from the GCC legs' own compilers:
`compiler/cbackend/src/codegen/c_decls.txt` (each name with its profiles) and
`compiler/cbackend/src/codegen/c_builtins.txt` (each built-in with GCC's type per leg,
and each leg's spelling of the `ffi` ABI types, so `LONG` is `int` on host
and `long int` on the Amiga profiles). A test re-derives both from the SDK
image's GCC legs, and the rc24 case checks the rc24 legs' entries. vbcc is not
GCC: its headers' typedef names are not checked, and it has no built-ins.

A name a compile leg's C compiler reserves is rejected the same way, with a
help that names the keyword: the C99 keywords, the C11 and later keywords
(`_Alignof`, `_Static_assert`, `_BitInt`), GCC's extension keywords and
built-in names (`__inline`, `__attribute__`, `__int128`, `__func__`,
`__LINE__`), on every profile, and on `hosted-amiga` vbcc's own keywords
(`__reg`, `__chip`, `__saveds`, `__section`). The GCC words were probed on
each pinned GCC: the SDK image's host, MinGW-w64, and m68k compilers, Ubuntu's
GCC 15, and the rc24 GCC 16.

| Limit | Effect | Guidance |
|---|---|---|
| Other C libraries and toolchains | The list covers the legs above; a host build against another C library or another compiler can still meet a macro the list does not hold | Use the SDK image or the rc24 toolchain, or rename the local |
| vbcc predefined macros | vbcc cannot print its own predefines. Every predefine found by probing `vbccm68k` on the compile matrix's line is reserved-shaped (`__VBCC__`, `__M68000`, `__INTSIZE`, …) and escaped by that rule; a non-reserved predefine nobody has found would be missed | Rename a local that a vbcc predefine rewrites |
| An `ffi` binding to a name only the runtime pieces appended after the program define as a macro | The macro list holds every macro the whole unit defines, including those of the runtime pieces that follow the program (on `hosted-amiga`, the 2.0+ runtime's headers), which cannot reach a user prototype; such a binding is rejected although it would build | Call the function through a standard-library module, a runtime helper, or a differently named C wrapper |
| A C compiler newer than the probed ones | A newer GCC can reserve a word the list does not hold; a binding of that name is accepted and fails the C build | Rename the binding; report the word so it joins the list |
| An `ffi` binding on `hosted-amiga` to a C library function vbcc's headers define as a macro (`memcpy`, `memset`, `strlen`, `strcmp`, `putchar`, `abs`, `atoi`, and 19 more) | Rejected with `E11101`: vbcc's headers rewrite the call to an inline (`strlen(p)` becomes `__asm_strlen(p)`), which breaks some prototypes on vbcc; others (`labs`, `strcmp`) would still build on both compilers | Use the standard-library equivalent, or bind a differently named C wrapper |
| A local spelled like one of the program's own symbols | A local named like a mangled function or global (`cl_Main_helper`) or a generated type (`ClPoint`, `ClSlice_u8`) is not escaped and hides that symbol inside its function | Do not name locals with the `cl_` or `Cl` prefixes |

### Runtime symbols and generated helpers

The compiler mangles a user definition to `cl_<module>_<name>` and a generic
function instance to `cl_<function>__<typekey>`. The runtime shim and the
emitter's own helpers use the same `cl_` namespace, so a legal source name
could emit two conflicting C definitions. The emitter checks every user
function and global against the names the selected profile's shim defines, the
helpers it writes into every unit (`cl_str`, `cl_string_view`, `cl_zero_ClStr`),
the generated helper families (Box helpers `cl_box_alloc__*` and
`cl_box_drop__*`, drop helpers `cl_drop__*` and `cl_drop_arr__*`, zero
helpers `cl_zero_Cl*`, lifted lambdas `cl_lambda_*`,
hook support `cl_hook_*`), the initializer `cl_init_<module>` of each module
in the program, and the instance family `cl_<g>__` of every declared generic
function `g`. A colliding
declaration gets a deterministic `__user` suffix, and the suffix grows until it
misses every runtime name, emitted helper, instance, and other user spelling.
Generic instance symbols are assigned once before emission, in the order the
compiler discovers the instances: an instance that would meet a helper, a
runtime name, or an earlier instance's symbol takes the same suffix.
A declaration or instance outside these families and sets keeps its ordinary
symbol. One whose spelling enters a reserved family takes the suffix even when
the program emits no matching helper or instance (a generic `box_alloc<i32>` in
a program without a `Box<i32>` is `cl_box_alloc__i32__user`), so a program that
already built can see such symbols renamed; nothing else changes.

| Source shape | Ordinary symbol | Emitted symbol |
|---|---|---|
| `module socket; func open` | `cl_socket_open` | `cl_socket_open__user` |
| `module zero; func ClSlice_u8` | `cl_zero_ClSlice_u8` | `cl_zero_ClSlice_u8__user` |
| `module init; func foo` beside module `foo` | `cl_init_foo` | `cl_init_foo__user` |
| `module get; func _Point` beside `get<Point>` | `cl_get__Point` | `cl_get__Point__user` |
| `module box; func alloc__i32` beside a `Box<i32>` | `cl_box_alloc__i32` | `cl_box_alloc__i32__user` |
| `module zero; func ClRec` beside `struct Rec` | `cl_zero_ClRec` | `cl_zero_ClRec__user` |
| `module string; func view` | `cl_string_view` | `cl_string_view__user` |
| generic `box_alloc<T>` at `i32` beside a `Box<i32>` | `cl_box_alloc__i32` | `cl_box_alloc__i32__user` |
| generic `get__Holder<T>` at `i32` beside `get<Holder<i32>>` | `cl_get__Holder__i32` | the later instance: `cl_get__Holder__i32__user` |

Because the order of discovery picks which of two colliding instances is
renamed, an unrelated call can change which one carries the suffix. Emitted
names are not an ABI, and the result is the same for the same program.

An explicit `ffi` name is a literal C symbol and is never renamed. Re-declaring
a public standard-library prototype with the same shape is allowed; a different
shape, a binding to an internal shim helper, or a name the emitter defines for
this program (a generic instance, a fixed prelude helper, or an emitted Box,
drop, zero, lambda, or hook helper) is rejected with `E11101` at the declaration. A
helper spelling the program does not emit (`cl_box_alloc__u8` with no
`Box<u8>`) stays legal. An `ffi` literal that spells one of the program's own
mangled function or global symbols (`ffi c { func cl_Main_helper(…) }` beside
`func helper` in `module Main`) is not checked: a different shape fails the C
build with conflicting types, and the same shape binds the `ffi` call to the
user's function. The regression tests build and run the instance, Box,
zero, string, and lambda shapes on host and both hosted-amiga profiles and the
hook shape on host, emit and cross-build the `socket.open` and `zero.ClSlice_u8` shapes, and a unit
test pins the `init.foo` rename.

### Line mapping of emitted C

Every top-level item the compiler writes after the unit's first `#line` (each
module initializer, function and generic instance, lifted lambda, hook
trampoline, wrapper, and environment-stack helper, and the entry stub) starts
with its own `#line`, naming the `module` declaration, the `func` line, the
lambda's line, or the root `main` declaration, so a C diagnostic in a
function header names that line. On
`hosted-amiga`, each appended runtime file starts with
`#line 1 "compiler/runtime/<file>"` (`shim_hosted_amiga_20.c` through
`shim_hosted_amiga_optional_rtg.c`), so a diagnostic or a debugger frame in the
runtime names the runtime file and line instead of the last Clorraine line.

| Limit | Effect | Guidance |
|---|---|---|
| Runtime files are not on your disk | The `compiler/runtime/` paths name files in the Clorraine source tree, which an installed toolchain does not ship, so a debugger shows the file and line of a runtime frame but no source text | Read the runtime file in the Clorraine repository at the matching version |
| Hoisted declarations | A function's hoisted local declarations follow its header, so their lines are counted on from the `func` line and a diagnostic in one can name a later source line | Read the emitted C at the reported line, or the function's `func` line |
| Several C lines from one source line (issue #351) | Statements of one source line share one `#line`, and a C compiler counts on from it, so the second and later C lines of that source line are attributed to the following source lines; one statement can write several C lines | Read the emitted C at the reported line |
| A statement that returns to an earlier line after a closing brace (issue #344) | The directive of the closing brace is not remembered, so the implicit `return` of a function maps to the brace's line instead of its last statement's | Read the emitted C at the reported line |
| Statements of a lambda lifted from a module initializer | A lambda spelled in a module-level initializer, a function value or an invoked lambda (`let g: i32 = (() => 3)();`), starts at its own line, but its body's statements map to line 1 of the program's first source file, as before | Declare a named function, or move the lambda into a function |
| The prefix runtime and the declarations before the first `#line` | The prefix shim, typedefs, prototypes, and globals keep the C file's own line numbers, as before | Read the emitted C at the reported line |

### Source paths in emitted C

`clorraine build`, `run`, and `emit` pass each source that lies inside the
working folder to the compiler relative to that folder, with `/` separators,
so the `#line` directives and the diagnostics name `main.clo` or
`sub/lib.clo` wherever the project sits, and the same project gives the same C
whether a source is named by its absolute path (as the VS Code extension does)
or relatively. The folder and the directory that holds each source are
resolved first, so `../proj/main.clo` run from `proj` is `main.clo`; the file
name stays as written, so a symbolic link keeps its own name. A relative name
that starts with `-` is written `./-name.clo`. On Windows, `\` and `/` both
separate and the comparison ignores ASCII case; those rules are tested through
the path function on Linux, and the driver has not yet run them on a Windows
host, where an unresolved source falls back to the spelling given.

| Limit | Effect | Guidance |
|---|---|---|
| A source outside the working folder | Passed as given, so an absolute path to it still reaches the `#line` directives | Run the driver from a folder that holds every source |
| `clc` called directly | `clc` keeps every path exactly as its command line spells it, absolute ones included | Pass relative paths to `clc`, or use the driver |
| A missing or unresolvable source | Passed as given, so the read error names the spelling you wrote | Fix the path |
| Debug builds record the C compiler's folder | A `-g` object still holds the absolute folder the C compiler ran in (DWARF `DW_AT_comp_dir`), even though every `#line` is relative | Strip debug information before you share a debug build |

## 7. Compiler edge cases outside the robustness closeout

The robustness closeout fixed the six recorded latent defects and the enum
conversion path. The following accepted-source edge cases remain. They are
pre-existing, are not regressions from the closeout, and have no shared
workaround beyond the notes here.

The v1.1.1 patch fixes a function-body nested fill into `volatile` storage:
the fill rows, place-valued and impure prefix rows, and run-time indexed
elements now store each leaf through the volatile lvalue instead of calling
`memcpy`. The remaining volatile-copy cases are listed with the other edge
cases.

| Edge case | Current behavior | Guidance |
|---|---|---|
| An imported or module-qualified enum or handle type name used as a cast (`import { E }`; `E(2)`, `lib.E(2)`, `Buffer(0)`) (#150) | Rejected with `E10309` ("value of type 'E' is not callable"), although the same cast is accepted in the declaring module. | Convert the value explicitly to the backing scalar, or declare the conversion in the same module. |
| A type-name call with zero or more than one argument, explicit type arguments, or a call-site marker (`E()`, `E(1, 2)`, `E<T>(2)`, `E(borrow x)`) (#150) | Only the exact `T(expr)` form is a cast. Any other form stays on the call path and fails the strict build with an implicit declaration. | Pass exactly one unmarked expression and no type arguments. |
| A non-integer explicit enum member (`A = true`, `A = 1.5`, `A = "x"`) (#150) | The declaration is accepted and the member is emitted as its ordinal; an auto member after it is accepted unchecked. | Use an integer constant expression; cast a bool with `u8(...)` and reject a float or string at the source level. |
| A runtime integer converted to a handle (`Box(n)`) (#150) | The host 64-bit strict build reports `-Werror=int-to-pointer-cast`; the m68k build accepts it. | Use the handle's constructor or a constant address; the host strict build is the acceptance signal. |
| A runtime integer converted to a raw pointer (`*raw i32(a) = 12` with `a: usize`) (#150) | The host 64-bit strict build reports `-Werror=int-to-pointer-cast`; the m68k build accepts it. | Keep the pointer in a `raw` binding instead of an integer. |
| The address of a `volatile` module global (`let p: raw u32 = unsafe &g;` with `volatile let g: u32`) (#150) | The emitted pointer drops the qualifier, so the strict build rejects it with `-Werror=discarded-qualifiers` on host and m68k. | Read and write the global directly, or keep the register behind an overlay type. |
| A module `const` that does not fold in the body used as a `case` label (#150) | The label emits the mangled symbol and the strict build rejects it as a non-constant case label. A const that folds in the body is accepted. | Use a literal, a const that folds in the body, or a chain of `if` tests. |
| A constant `MIN / -1` or `MIN % -1` (#150) | The guard traps first, but the C still contains the undefined operation and the strict build may reject it. | Use a non-constant dividend or a guard that the compiler can fold; the runtime trap is the defined behavior. |
| A statement pure conditional fill (#150) | The value expression, including its condition, is repeated for each element; a volatile condition is read once per element. | Use a temporary condition or a loop when the condition has a side effect. |
| A module fill that covers no slot with an impure or struct value (#150) | The prepared local is not read; the strict build reports an unused variable. | Ensure the prefix covers at least one slot, or use a statement fill. |
| A fixed-array row-place field (#150) | The row bounds guard is emitted twice. | No action; the first guard traps before the access. |
| A whole-array assignment or move into a volatile array (`g = other`, a call result, a self-reading literal) (#150) | The shared fixed-array store core still emits `memcpy` into the volatile object; the strict host build rejects it. | Fill the array element by element, or copy through non-volatile storage. The nested fill itself is fixed in v1.1.1. |
| A volatile array used as a copy source into a row temporary (#150) | The row-temporary fill still emits `memcpy` from the volatile source; the strict host build rejects it. | Copy through a non-volatile binding, or fill from the source directly where the shape allows. |
| A member or element of a by-value struct or conditional rvalue used as a prefix row (`make().r`) (#150) | The row-temporary fill takes the address of the rvalue, which C rejects. | Bind the rvalue to a local first, then use its member or element. |
| A struct-literal prefix element with a fixed-array field, into a volatile array (#150) | The struct-field store path does not carry the outer target's volatile qualifier, so it may emit `memcpy` into volatile storage. | Fill the field element by element. |
| A `for borrow` alias over volatile storage, or a `borrow` call argument taken from a volatile field (#150) | The borrow conversion or the call argument discards the `volatile` qualifier before the fill; the strict build rejects it. | Access the volatile storage through its original lvalue or an explicit volatile intrinsic. |
| Two modules that declare enums of the same name, or a struct in one and an enum of its name in the other (#148) | The emitter keeps one declaration per enum name, so a member both declare reads the kept declaration's value (`Color.Red` can print the other module's `Red`); a member only the other declaration holds fails the C build with an undeclared `__cl_undeclared_Color_Blue`, and so does a member written with its module or through an import alias (`lib.Color.Red`); and a member only the first module (in module-name order) declares can be rejected with `E10212`, in that module or through an import or a qualified path (`lib.Color.green`) in another. A struct and an enum of one name fail the C build, or the enum's own module is rejected with `E10200`. | Give enums unique names across the program's modules. |
| In a generic body, a conditional as an argument of a type parameter's type in a call that `&&`, `||` or a conditional may skip (`c && eat<T>(!c ? mk("x") : a) > 0`) (issue #391) | Accepted, but the argument is evaluated although the call is skipped: its side effects happen and its value leaks. | Use an `if` around the call, or bind the argument inside the branch. |
| `*p = renew(borrow *p)` with a raw pointer `p`, when the called function replaces an owned field (issue #392) | The replaced field is freed twice. v1.5.0 does so for a named variable too (`v = renew(borrow v)`). | Store the result in a local first: `let t: P = renew(borrow *p); *p = t;`. |
| A conditional store whose literal arm moves owned parts out of the destination through a raw pointer (`h = c ? H { x: p.x, y: mk() } : other;` with `p = &h`) (issue #393) | The moved part is freed with the old value and read afterwards (use after free). v1.5.0 does so for `h.x` too. | Move the part to a local before the store: `let t: P = p.x; h = c ? H { x: t, y: mk() } : other;`. |
| A growable array in a generic body whose element is a fixed array (`arrayNew<T>()` with `T` as `String[5][13]`) (issue #401) | Accepted, and safe code: with more than 64 owned values in one element the release reads outside the array and crashes. A smaller element array of owned values fails the C build. | Put the array in a struct: `struct W<T> { v: T; }` and `arrayNew<W<T>>()`. |
| `return *p;` with a raw pointer to a fixed array (issue #394) | The function returns an array of zeros. The strict C build accepts it. | Copy the array to a local and return the local. |
| `a = *p;` with a raw pointer to the fixed array `a` itself (issue #395) | The array ends up empty and its owned elements leak. | Do not store an array into itself through a pointer. |
| `*(&x)` of a fixed-array parameter `x` (`let v: i32[4] = *(&x);`) (issue #396) | Reads past the parameter on the stack; the strict C build accepts this form. Other uses of the address fail the C build (issue #318). | Use `x` itself. |
| An owned reassignment whose right side reaches the destination's old value only through unsafe code that the store itself cannot see in shapes other than a global `raw` pointer to a matching storage type: another raw pointer to the same storage reached through a raw parameter, a raw field of a parameter (`h.ptr.s = …`), a copy-captured raw pointer, a move from the pointee itself (`s = *q` with `q: raw String = &s`), a raw-pointer read inside a conditional arm or a struct-literal field, or a string or array view made from an opaque handle (issue #129) | The old value is released before the right side runs, so the right side reads an empty value (the slot is cleared first), not freed memory; in the pointee move the moved value is lost. | Read the value into a local before the assignment. |
| A statement that stores, returns, or `take`-passes a view, pointer, or handle, or writably lends one, into a place that outlives the statement (`let d: u8[] = bytes(stringOf("hello"));`, `let h: H = H { c: toCString(stringOf("alpha")) };`, `xs.push(take v)`, `return h;`); also any call that passes a value holding a `raw` pointer or a value of a type parameter (in a generic function), a call through a function value, closure, or callable type parameter, a lambda with a `borrow` capture, any call in a function that takes the address of a view, every call and module initializer in a program whose own code (not the standard library) handles a `raw` pointer to storage that can hold a view or a pointer, or casts a view or a `String` to `raw`, an element loop whose element can hold a view or whose element's address is taken, and a module-level `let` whose type can hold a `raw` pointer (its initializer keeps them until the module's initialization ends) | Every compiler-generated owner the statement creates (an unnamed `String` or handle result, an owned argument) stays alive until the function returns, instead of being released when the statement ends; in a loop, each iteration releases the previous iteration's owner when it makes the next one. The owners only live longer; other statements release their temporaries when they end. | To release a temporary early, bind it to a local inside its own block. |
| A view of a compiler-generated owner the function keeps until it returns (a call argument, as in `unsafe { q[0] = view(stringOf("x")); }`, or a template stored through such a local pointer as in `unsafe { *pv = $"t{n}"; }`), stored through a raw pointer held by a local of the function (`let` or `const`, also as a raw field or element of a struct or array local) that names storage outside the function (a pointer copied from a parameter or a global); or a named local or a call result that holds a generated owner's view (`let w: str = view(stringOf("x")); unsafe { p[0] = w; }`, `unsafe { p[0] = mk(view(stringOf("t"))); }`) stored through any raw pointer; or a conditional of struct literals whose struct also owns a field (`p[0] = flag ? OH { s: stringOf("a"), h: … } : OH { s: stringOf("b"), h: Holder { names: [view(stringOf("g")), "v"] } }`) (issue #283) | Accepted: the owner is released when the function returns, or when the local's block ends, so a later read is a use-after-free. The check does not trace a named local's, a call result's, or a materialized owning struct's backing. Every other compiler-generated owner or temporary stored as a view through a raw pointer, directly or as a field or element of a stored struct or array literal or one arm of a conditional, is rejected with `E10030`, including one made in a loop or a `defer` block. The check is conservative: it also rejects shapes that ran, for example a read inside the same `unsafe` block (`unsafe { *pv = stringOf("t"); println(v); }`), a store whose view is never read, a view-typed field of an owning call result (`unsafe { *pv = mkRec().name[0]; }`, where the view does not live in that result), a loop that stores through the same pointer on every pass, and a call argument's view stored through a parameter, capture, global, or call result and read only before the function returns. A view of a named owner stored through a raw pointer follows the `unsafe` contract. | Keep the value in a named `String` that outlives every read of the stored view. |
| A template stored as a view through a raw pointer that is not rooted in a frame local (a `raw str` parameter, a global `raw`, or a call-result pointer: `func put(p: raw str) { unsafe { *p = $"t{n}"; } }`) (issue #289) | The template's `String` is never released, so each such store leaks it. A frame-local raw pointer binds the template to a function-scoped owner and releases it on return. | Build the text in a named `String` that outlives every read of the stored view, and store a view of it. |
| In a generic body, a conditional passed to a `borrow` parameter of type `T` before an argument that must be evaluated first (issue #314) | Reports `W10001 unnecessary lend of duplicable 'value'`, naming a compiler-internal binding; the program is accepted and runs correctly. | Ignore the warning, or bind the conditional to a local. |
| A `defer` that reads a local initialized after an earlier `defer` whose body contains `return` (`defer { if (k == 1) { return; } } let c = stringOf("c"); defer { println(c); }`) (issue #316) | Rejected with `E10021: 'c' may be used before it is initialized`. | Initialize the local before the returning `defer`, or move the `return` out of the deferred body. |
| Storing a growable array of owned values into an element chosen at run time (`xs[i] = fresh;` with `xs: Array<String>[2]`) (issue #398) | On `develop`, not in a release: accepted, but the C build fails (`'&xs[…]' is a pointer`). `xs[i] = arrayNew<String>();` fails in v1.5.0 too. A constant index, an array of plain values (`Array<i32>`) and a struct that holds the array work. | Use constant indexes in an `if` or `switch`, or put the array in a struct. |
| A discarded conditional over function values with a lambda in a nested arm (`c ? (d ? p : (e ? (z: i32) => z + 1 : q)) : q;`) (issue #399) | On `develop`, not in a release: accepted, but the C build fails with an undeclared `$cl_closure__…`. | Store the conditional in a `let`, or drop the statement. |
| A generic call as a statement whose result is a fixed array only at the instance (`id<i32[4]>(p);`, or `two<i32>(1, 2);` with the result `T[2]`) (issue #400) | Accepted, but the C build fails. | Store the result in a `let`. |
| A struct named `Str` or `StrPart` (issue #402) | Accepted, but the C build fails (`conflicting types for 'ClStr'`). | Give the struct another name. |
| A private struct or enum of another module with the dotted name of a field (`Mode.low.high()` with a module `Mode.low` that has a private `struct high`) (issue #403) | Rejected: the private type hides the field (`E10309`). | Rename the type or the field. |
| `volatile` on a pointer: a field `list: volatile raw u8` or `volatile let g: raw u8` (issue #405) | Accepted, and the C qualifies what the pointer points at, not the pointer: the C compiler can drop or merge writes to the register, with no message. Reading such a field, and a `volatile` function pointer, fail the strict C build. Integer registers and the volatile intrinsics are right. | Declare it `volatile usize` and cast: `(*p).list = usize(a);`, `raw u8((*p).list)`. |
| A handle or struct with `_` or `Q` in its name in an `ffi` declaration (`handle Queue`, `struct My_Node`) (issue #406) | Accepted, but the prototype names another type than the declaration, so the C build fails. | Give the type a name without `_` and `Q`. |
| Two modules that declare one C function in `ffi` blocks with different types (issue #407) | Accepted, but the C build fails (`conflicting types`). Within one module it is `E11101`. | Declare the function in one module and import it. |
| A `sizeof` divided by a `sizeof` (`sizeof(R[4]) / sizeof(u32)`) (issue #408) | On `develop`, not in a release: accepted, but the strict C build fails (`-Werror=sizeof-array-div`, or `sizeof-pointer-div` for a pointer). | Store one of the two in a `let` first. |
| An `ffi` signature that names an enum through an import alias (`import { Color as Tint } from …;` and `func apply(t: Tint): i32;`) (issue #409) | Accepted, but the prototype has a pointer instead of the enum's type, and the C build fails. | Import the enum under its own name. |
| A generic `main` (`func main<T>(): i32`) (issue #410) | Accepted, but the C build fails with an undeclared function. | Remove the type parameter. |
| An `ffi` binding with another type for a C function that only a library module binds (`FreeString`), in a program that does not load that module (issue #411) | Accepted, but the C build fails (`conflicting types`). With the module loaded it is `E11101`. | Use another C name. |
| A function pointer returned by an `ffi` function (`ffi c { func pick(n: i32): func(i32): i32; }`) (issue #404) | Accepted, but the C build fails on the Amiga profiles, where `LONG` and `i32` are different types; with `bool`, a `raw` pointer, a view or an array in the signature it fails on every profile. | Return the pointer as `raw u8` and call it through a second C function that takes it: `func call_picked(chosen: raw u8, n: i32): i32;`. |
| An enum cast as a statement (`Col(1);`) (#150) | Accepted, but the strict C build fails with an implicit declaration of `Col`. | Drop the statement; it has no effect. |
| A local that is read only after a `switch` whose arms all return (#150) | Accepted, but the strict C build fails (`variable … set but not used`). | Remove the code after the `switch`; it never runs. |
| A raw self-move of a fixed-array field (`unsafe { let p: raw Wrap = &w; p.xs = p.xs; }`) (issue #317) | No store is emitted and the strict C build fails (`variable 'p' set but not used`). | Drop the self-move. |
| The address of a fixed-array parameter as `raw T` in a generic body (`let p: raw T = &a;` at `T = String[2]`), or a `[borrow a]` capture of a fixed-array parameter in any function (issue #318) | The emitted C assigns an incompatible pointer type and does not build. | Pass a pointer from the caller, or copy the array into a local first. |
| In a generic body, `raw T[2]` of a fixed-array parameter (`let p: raw T[2] = &xs;` at `T = String`) (issue #319) | Rejected with `E10200: cannot convert 'raw String[2]' to 'raw String[2]' implicitly`. | Copy the array into a local first. |
| A local inferred from `null` used as an element of a scalar array literal (`let n = null; let a: i32[2] = [n, 0];`) or as a scalar field initializer (issue #321) | Accepted, but the emitted C does not build (`-Wint-conversion`). | Write the value directly. |
| An inferred both-null conditional (`let z = c ? null : null;`) on `hosted-amiga` (issue #332) | Accepted and correct on host, but the emitted C spells both arms as `0`, so the strict m68k build rejects `z = (c ? 0 : 0);` (an `int` assigned to `void *`). | Write `null` directly (`let z = null;`). |
| A call that lends a place and passes the same place to a `take` parameter in a later argument (`lenS(x, sinkS(x, k++))`) (issue #307) | Accepted, although the move happens while the place is lent to the same call. The `take` empties the place before the call runs, so the lend reads an empty value; in a generic body at `T = String` it is a use-after-free. | Pass the value to the `take` call in a statement of its own, or lend a copy. |
| A generic function with a nested element loop (`for (row in xs) { for (v in row) { … } }` with `xs: T`) instantiated at a type whose element cannot be iterated (`T = String[2]`, `T = i32[3]`) (issue #308) | Accepted by the checks, then stopped by an internal compiler error (exit 101, no output) instead of reporting `E10043` at the inner loop. A single-level loop over a non-iterable instance reports `E10043`. | Instantiate the function only at types whose elements are arrays. |
| A by-value element loop (`for (x in xs)`) in a generic function over `T[N]`, `T[]`, or an each-loop, instantiated at an owning element type (`countS<String>(s)` with `xs: T[3]`) (issue #309) | Accepted, and each element is released twice when the loop ends (a double free). The same loop over `String[3]` in a non-generic function is rejected with `E10040`. | Write the loop as `for (borrow x in xs)`. |
| A generic function instantiated in one module while an earlier module (in dotted-name order) declares a function of the same simple name (issue #310) | Accepted without `E11101`; the C calls the instance (`cl_identity__i32`) but never defines it, so the C build fails. | Give the generic function a name no other module uses. |
| A field or an element moved out of an element of an array-literal, conditional, `unsafe`, or struct-literal temporary (`[mk(1)][0].a`, `(c ? mka() : mka())[0]`, `(unsafe mka())[0].a`, `Hold { xs: [mk()] }.xs[0].a`) (#150) | Accepted, although the language makes it an element move (`E10026`, as `mka()[0].a` reports). | Bind the array to a local and move the whole element. |
| A temporary `cstring` passed to an API that keeps the pointer: `openScreen`'s title, `createPublicPort`'s name (`openScreen(320, 200, 3, toCString(stringOf("T")))`) (#149) | The statement stores the returned handle, so the string behind the title is kept until the function that opened the screen or port returns. A screen or port that outlives that function (one returned to the caller, for example) points at released memory. | Keep the title in a named `String` that outlives the screen or port, and pass `toCString` of it. |
| A `defer` body that stores a view of a temporary into an outer local that a later `defer` reads (`defer { println(v); } defer { v = view(stringOf("x")); }`) (issue #121) | Accepted. The temporary is released at the end of its `defer` statement, so the later read is a use-after-free. | Store an owned `String` in the outer local, not a view. |
| A lambda with a `borrow` capture that stores a view of a temporary into the captured local (`([borrow v] () => { v = stringOf("x"); return 0; })()`, or a view a generic callee makes and passes to the closure) (issue #122) | Accepted. The temporary is released when the statement that made it ends (or when that callee returns), so a later read of `v` is a use-after-free. | Store an owned `String` in the captured local, not a view. |
| A loop condition or loop-body statement that passes a view of a temporary to a call that keeps it (`while (pushed(borrow ys, view(stringOf("x"))))`, where `pushed` pushes its `take` argument into `ys`; `add(borrow xs, view(stringOf($"s{i}")))` in a loop body) (#149) | The owner behind the view is released when the statement runs again, so a view stored by an earlier iteration points at released memory. | Store owned values (`Array<String>`), or make the value in the loop body. |
| A function that pushes a view of its own temporary into a writable-lent array (`xs.push(view(stringOf("x")))` or `add(borrow xs, view(stringOf("x")))` inside `fill(borrow xs: Array<str>)`, also from a generic function) (issue #135) | The temporary is released inside the callee, so the caller's later read of the element is a use-after-free. | Push owned values (`Array<String>`), or pass the text in from the caller. |
| A module-level `raw` pointer that points into a temporary its own initializer made (`let p: raw u8 = unsafe raw u8(toCString(stringOf("x")));`) (issue #140) | The temporary is released when the module's initialization ends, so a later read through the pointer is a use-after-free. | Point the global at storage that outlives initialization, such as another module-level binding. |
| A module-level initializer whose global holds a view selected at run time through a fresh struct or array projection (`let s: str = Wrap { name: stringOf("owner"), cells: [stringOf("v0"), stringOf("v11")] }.cells[idx()];` with run-time `idx`) (issue #109) | The selected backing stays alive for the global view; the unselected view backing of the projection is kept for the program too, so it is never released (a bounded leak). An unrelated temporary in an initializer whose view is static or comes from a reborrow helper is released normally. | Bind the selected value to a module-level `let` first. |
| A signed division whose dividend widens a narrower unsigned value (`i32(small) / zz`, `small: u8`) (issue #111) | The emitted overflow guard compares the widened value with the type's minimum, which GCC proves always false; the strict debug build fails with `-Werror=type-limits`. | Divide in the unsigned type, or widen into a local first. |
| A `raw` cast of a string view (`raw u8(v)`, `v: str`) (issue #112) | The cast is emitted on the view struct itself, which the C compiler rejects. | Cast the view's bytes through `toCString(v)` or a byte slice instead. |
| Any access through a dereferenced `Box` of a scalar or text (`unsafe *b`, `unsafe { *b = 7; }`, `(*b)++` with `b: Box<i32>`) (issue #114) | The checker gives `*b` no type, so the emitted C dereferences a `void *` and does not build. In a generic body the statement `(*b)++` on a `Box<T>` stops with an internal compiler error (exit 101). | Read inside `boxWith(borrow b, (v: i32) => { … })` and write with `boxSet<i32>(borrow b, v)`, both from `std.mem`. |
| Pushing or setting a view of a temporary `String` into an `Array<str>` that outlives the function that made the `String`: the array is returned, belongs to a `borrow` parameter, is reached through a pointer the function reads (a `raw` module binding or a call result), or the push runs inside a loop or a lambda (`xs.push(stringOf("xy"))`) (issue #119) | The string is never released (a leak); the leak is what keeps the pushed view valid. When the array dies in the same function, outside a loop, the string is released normally. | Push owned values (`Array<String>`). |
| A view of a named local `String` pushed into an `Array<str>` that the function returns (`let v: str = s; xs.push(v); return xs;`) (issue #338) | Accepted; the `String` is released at return, so the caller reads freed memory. | Push owned values (`Array<String>`). |
| A callee that stores its `str` argument through a raw pointer it reaches by itself, inside `unsafe` (`func stashG(take s: str) { unsafe { (*gp).push(s); } }` called as `stashG(stringOf("xy"))`, where `gp` is a module-level `raw Array<str>`), also through a generic callee at `str`, a `func` value, or an `ffi` pointer (issue #339) | The caller releases the `String` when it returns, so a later read of the stored view reads freed memory. | Store owned values (`Array<String>`) through the pointer, or pass a `String` the caller keeps alive as long as the storage. |
| A callee that stores a read-lent parameter into a writable lend (`func add(borrow xs: Array<str>, v: str) { xs.push(v); }`) (issue #120) | Accepted, although it should be rejected (`E10034`); the stored view is valid only while the caller's backing outlives the array, and when the call runs in a loop with a temporary's view it reads freed memory (see #149). | Store owned values (`Array<String>`), or keep the backing alive as long as the array. |
| A call that lends a value writably together with a read-only lend of one of its parts (`g(borrow x, x.s)`, `h(borrow ys, ys[0])`) (issue #131) | Accepted, although the overlapping lend should be rejected (`E10032`); if the callee replaces `x.s`, the read-only argument can be a released value (use-after-free). | Copy the part into a local before the call. |
| A writable lend of a duplicable fixed array (`setFirst(borrow buf)` on a `u8[2]`) (issue #123) | The callee writes the caller's array, though a lend of a duplicable value should affect a copy; a read-only fixed-array parameter also sees the caller's later writes. | Copy the array into a local and lend the local. |
| A loop that reassigns `s` from a view of `s` (issue #124) | Rejected with `E10031`, while the same two statements outside a loop are accepted. | Copy the view into an owned `String` first. |
| `Array<u8[]>` (an array of byte views) (issue #125) | The emitted C names an undefined `ClSlice_u8` typedef and does not build. | Use an array of a struct that holds the view. |
| A volatile intrinsic dot call in a module-level initializer (`let V: u8 = unsafe R8.readVolatile8();`), or on a type-parameter receiver whose instance has a callable field of that name (`x.readVolatile8()` with `x: T` at `T = F`) | The initializer form is rejected with `E10212`, as before dot calls reached the intrinsic; the generic form is the intrinsic at every instance, so the field is not called and the instance reports `E10200`. | In an initializer, write the free form `readVolatile8(R8)`; call the field in a concrete helper. |
| A row slice used only inside a function-pointer field (`struct S { f: func(P[][2]): u8; }`) (issue #198) | The row slice is declared after the struct that names it, so the emitted C does not build. | Use the row slice in a function parameter, or pass a struct that holds the rows. |
| An `assert` or `panic` dot call that cannot reach its free form at a generic instance (issue #269): `c.assert(1)` with `c: T` at an instance whose type has a callable `assert` field, `c.v.assert(m)` whose member has one, `c.m.panic()` with `c: T` and a text member `m`, an indexed member receiver (`c.v[1].assert(m)`), and `x.panic()` with `x: T` at an instance whose type has a callable `panic` field or is a raw pointer | Rejected: `E10218` at the instance for a callable field (the call lowers as the intrinsic at every instance, so the field is not called), and `E10212` for `c.m.panic()`, whose free form `panic(c.m)` does not build either, and for `c.v[1].assert(m)`; `x.panic()` at a `panic`-field or raw-pointer instance reports the free form's `E10200` (the concrete twin calls the field, or reports `E10212` for the raw receiver). A pointer operation such as `(c.v + 1).assert()` also keeps `E10218` when the callable field is only known at the instance (#203). | Call the field in a concrete helper; pass a `str` message to `panic`. |
| In a generic body, a write through a raw value only known at the instance (`unsafe { h.ptr.f = 4; }` with `h: T`, a `[h]` capture of it, or `p.f = 4` with `p: T` at `T = raw S`) (issue #293) | Rejected with `E10024`, `E10023`, or `E10402` at the declaration; the concrete forms are accepted. | Write the explicit dereference: `(*h.ptr).f = 4`. |
| `readFile` or `writeBytes` with a view of 2 GiB or more (issue #272) | The length is passed as an `i32` and wraps negative: `readFile` returns `0`, which reads as end of file, and `writeBytes` returns `-1`; nothing is transferred. | Transfer in chunks below 2 GiB. |
| A `freestanding` m68k debug build of a program with float arithmetic (issue #273) | The link fails: the soft-float helpers in `libg.a` refer to the AmigaOS math library bases, which no freestanding object defines. Release builds (`-O2`, `-Os`) of the same programs link when the float operations fold away. | Build with `--release`, or keep float arithmetic out of freestanding code. |
| A `let` in a nested C `for` whose conditions make temporaries and whose inner body has a `continue` (issue #137) | Rejected with a false `E10021` ("may be used before it is initialized"). | Move the `let` out of the inner loop, or restructure the `continue`. |
| `offsetof` under vbcc (#150) | vbcc's headers do not declare `offsetof` for the emitted unit, so a hosted-amiga program that uses `offsetof` fails the vbcc build with an implicit declaration; m68k GCC builds it. | Use m68k GCC for a program that needs `offsetof`. |
| The compile matrix's vbcc line (`vc +aos68k -c99 -O2 …`) typed by hand in the SDK image (issue #103) | `vc` finds its configuration for `+aos68k` through its own lookup, which misses it at random and reports `No config file!`. The gate harnesses and the SDK scripts name the configuration and never meet it; the `hosted-skeleton` example's Makefile and the spike records still use the bare name. | Name the configuration: `vc +/opt/amiga/bin/aos68k -c99 -O2 …`, or run the same command again. |
| Nested loops (issue #156) | The ownership check of a loop body runs at least twice per nesting level, so compile time doubles with each nested loop: 14 nested `while` loops take about 3 s on a debug build and 20 take about 37 s on a release build. The language server runs the same check on every edit. | Keep loops shallow; move an inner loop into a helper function. |
| Several `defer` blocks with a `return` in them in one scope (issue #386) | A deferred block that can return leaves in two ways, and the older blocks are written after each, so every such block doubles the function's C and multiplies the compile time: with 60 nested `if`s around each `return`, four blocks take 0.4 s and six take 10 s on a release build. | Keep one returning `defer` per scope, or store the condition in a local that one last `defer` reads. |
| A function whose C nests deeper than 65,536 levels, counting each statement, expression and parenthesis | The compiler stops with `internal compiler error: C printer: nesting deeper than 65536 levels in <function>` and writes no file, instead of running out of stack. The parser's limit of 1,024 levels keeps written code near 5,000; only the copies of deferred blocks that return add up beyond it, and no program that finishes compiling is known to reach the limit. | Move nested code into helper functions. |
| A long run of statements that each wrap the previous binding's inferred type (`let a1 = [a0]; let a2 = [a1]; …`) (issue #159) | Compile time, memory, and emitted C size grow faster than the source: 1,500 such statements take about 3 s and emit 3.5 MB of C. | Keep value types shallow: a struct of fixed shape does not grow with each statement. |
| Large programs with many generic instances or functions (issue #340) | The per-instance drop plan raised compiler time and peak memory: a 512-wrapper generic workload (about 800 KB of source) takes about 16% more CPU and 402 MB instead of 258 MB, and 8,000 generated functions use about 66% more memory. The emitted C is unchanged. | Split very large generated sources into modules. |
| A local or global whose type is within a few hundred bytes of the 2^31 − 1 byte limit (issue #172) | Accepted on every profile, but m68k GCC rejects the object ("type … is too large", or a local frame above 2,147,483,392 bytes), so the Amiga and freestanding builds fail. A type over the limit reports `E11202` where it is written, where a literal builds it (`let b = [a, a];`, `W2<Mid> {}`), and once at a literal or written type in a generic function (a return type, a local's type, a type argument, a `sizeof` operand), naming the instance. | Keep single objects well below 2 GiB, or allocate data that large at run time. |
| A local or a zero literal of a very long chain of nested structs (`S_i { a: S_{i-1}; }`, a few thousand levels; `let v: S5000 = S5000 {};`) built with the host or m68k GCC (issue #355, split from #190) | The struct definitions and their zero helpers build in time close to linear (a 5,000-level chain in about 3 s), but the local's `{0}` initializer and the literal are still expanded through the whole nest: at 5,000 levels GCC takes about 16 s, and the strict build fails with `-Werror=missing-braces` (the issue #179 family). | Keep by-value nesting to a few hundred levels; hold deeper data behind a `Box` or `raw` pointer. |
| A module-level `const` that measures a generic instance (`const N: usize = sizeof(W<u8>);`), including a long generic chain whose deep arguments sit behind pointers (issue #178) | Accepted, but the emitted C names the instance's struct type, which nothing declares, so the C build fails. | Use the measured size in an array extent, or measure the instance inside a function body. |
| The zero value `S {}` of a struct whose first field is a nested array or a struct (`struct S { m: u8[8][3]; }`) (issue #179) | The emitted initializer fails the strict C build (`-Werror=missing-braces`). | Initialize the fields explicitly. |
| A local inferred from a member read on a type-parameter value (`let d = c.v;` with `c: U`), or from a generic call over one (`let d = id(c.v);`) (issue #199) | The local is emitted as `i32` at every instance: a float member is silently truncated (`let d = c.v; return d;` returns `2` for `2.5`; `let d = id(c.v); switch (d)` switches on the truncated value), and a struct member fails the C build. A `switch` directly on `d` with `let d = c.v;` reports `E10222` at a float instance. A member read through the local (`d.v`, `(d).v`, and chains of such locals) is checked per instance (`E10212`); uses of the local itself (operators, conditions, conversions, assignments) and reads through a copy, a lambda capture, an index step, or an `unsafe` step are not. A volatile dot call on such a local (`unsafe d.readVolatile8()` with `let d = c.p;`) reports `E10212` at the instance, while its free form `readVolatile8(d)` fails the C build. | Read the path directly (`c.v`, `c.v.v`) instead of through a local, or pass the member's value in as a concrete-typed argument. |
| A valid dot call on a member path of a type-parameter value (`c.v.f()` or `(c.v).f()` with `c: U`) (issue #203) | A missing member, a raw step outside `unsafe`, an index of a value that has none, and a constant index past the row on the path (`(unsafe c.v).v`, `c.v[1].w`, `c.v[5].v`), a non-callable field (`E10309`), and a name with no candidate (`E10212`) are reported per instance. A call that does have a candidate is not judged further: a callable field, a generic function, or a function whose first parameter does not take the receiver's type emits C that may not build. A callable field named like a volatile intrinsic (`c.v.readVolatile8()`) is not called: the call is the intrinsic and reports `E10200` at that instance. | Call the function form with a concrete-typed argument (`get(x)` in a concrete helper), or pass the member's value in. |
| An integer literal beside a type-parameter value in an ordering or arithmetic operation at a float instance (`x < 1`, `x + 1`, `1 >= x` with `x: T` called with an `f64`; also `c.v < 1` with `c: C<T>` at `C<f64>`) (by design; issue #225) | Accepted: a literal beside a bare type-parameter value, or beside a member the declaration types by a parameter, takes the instance type, so it computes as the float the instance gives (`x + 1` is `3.5` for `2.5`); the concrete twin `f < 1` with `f: f64` reports `E10200`. A literal beside a member read of a type-parameter value (`c.v < 1`, `c.v + 1` with `c: U`) is judged as its concrete twin and reports `E10200` at a float member when the literal fits `i32`; a wider literal reports `E10202` at the literal, where the concrete twin reports `E10200` at the member read. | Write the literal as a float (`1.0`) where the generic and concrete forms should read the same. |
| Generic pointer arithmetic whose operands each bring their own type, at a `raw` instance inside `unsafe` (`func f<T>(x: T, n: i32): T { unsafe { return x + n; } }` called with a `raw i32`; `let r = x + y;` at `raw u8`, `usize`; `(x + n) == z` at `raw i32`, `i32`, `raw i32`) (issue #236) | The declaration types the sum by its integer operand, and the instance emits it as integer arithmetic. Returned or stored into a typed place it is rejected with a false `E10200` ("cannot convert 'i32' to 'raw i32' implicitly"); stored into an inferred local, or compared with a pointer, it is accepted and the strict C build fails (`int-conversion`, `comparison between pointer and integer`). The concrete twin is accepted. A literal offset (`x + 1`) takes `T` and works. Accepting the general form needs the per-instance result typing after the IR gate. | Write the pointer arithmetic in a concrete function, or use a literal offset. |
| A generic arithmetic operation over two operands of different types that unify (`x + y` with `x: T`, `y: U` at `T = u16`, `U = u8`) (issue #245) | Accepted, as the concrete twin is, but emitted in the right operand's type: the sum is narrowed (`(x + y) > 200` prints `false` for `300` and `2`), and a literal beside it is judged against that narrow type (`(x + y) == 300` reports `E10202 literal does not fit 'u8'`). Pairs that do not unify are reported per instance as their concrete twins (`(x + y) < z`, `(x + y) / z`, `~(x + y)`). | Convert the operands to one type before the operation, or use one type parameter for both. |
| Arithmetic between a member read on a type-parameter value and an integer literal (`c.v + 4` with `c: U`) at an integer member other than `i32` (issue #217) | The operation is typed and emitted as `i32` at every instance: a `u32` member fails the strict C build, and a typed destination of the member's own type reports a false `E10200` (`let r: u8 = c.v + 4` reports `cannot convert 'i32' to 'u8'`). A float member reports `E10200` per instance, and a literal that does not fit the member (or `i32` beside a float member) is reported; a literal beside a member read whose base is a call result (`id(c.v).v + 300`) is not checked per instance, and beside an indexed member read (`c.a[0] * 2` with `a: f64[2]`) the operation computes in `i32` and truncates the value. | Bind the member to a local of its concrete type in a concrete helper, or pass the value in. |
| A function name used as a dot-call receiver (`dbl.ap(3)`) (issue #218) | Accepted; the emitted C names an undeclared identifier and does not build. | Call the function form: `ap(dbl, 3)`. |
| A qualified function used as a value where its module path is also an enum member (`let f = Mode.low.high;` with a function `high` in module `Mode.low` and a visible enum member `Mode.low`) | Accepted, but emitted C can name an undeclared identifier. A direct qualified call builds and runs on host. | Call `Mode.low.high()` directly, or use a local forwarding function as the value. |
| A dot call on an enum member with a function of that name in scope (`Color.green.name()` with `func name(c: Color)`; also through an import and as `lib.Color.red.name()`) (issues #244, #259) | Rejected in every spelling with `E10212` and `E10309`, although the function form is accepted. | Call the function form: `name(Color.green)`. |
| A dot call to a generic function on a local inferred from an imported enum member (`let q = Color.green; q.id();`), or a local inferred from a listed array of members passed whole to a generic parameter (`let arr = [Color.red, Color.blue]; first(arr)` with `first<T>(a: T[2])`), or an array literal of members passed with an explicit type argument (`keep<Color[2]>([Color.red, Color.green])`) (issue #295) | Accepted; the C does not build: such a local, or the literal's temporary, keeps its emitted `i32` type, so the C names an `unknown` instance or passes an `i32[2]` where the instance takes the enum. The direct call `id(q)`, `(Color.red).id()`, the literal `first([Color.red, Color.blue])`, and an element `id(arr[0])` use the enum's instance. | Call it directly (`id(q)`), or declare the local's type (`let q: Color = …`, `let arr: Color[2] = …`) and pass the local. |
| An enum member written with its module or through an import alias as a `case` label (`case lib.Color.blue:`, `case C.blue:` after `import { Color as C }`) (#150) | Rejected with `E10224` ("expression is not constant"): the constant folder does not read these two spellings. On an integer scrutinee the module-local twin reports only `E10200`. | Import the enum and write `case Color.blue:`. |
| A condition whose value is a generic call over a member read at an instance where the member is not `bool` (`if (id(c.v))` with `c.v: f64`); a generic call nested in another over a member read (`id(id(c.v))`); and a generic call that mixes a literal with a member read of another type (`id2(1.0, c.v)` at `c.v: i32`) (issue #203) | The condition is accepted and its C tests the value for truth, where the concrete twin reports `E10218`. The nested call emits an `unknown` instance at every instance, so its C does not build. The mixed call is accepted where the twin reports `E10200`, and a `switch` on it fails the C build. A conditional or an operation over member reads reports `E10218` at the instance. | Compare explicitly (`id(c.v) != 0.0`); bind the inner call to a typed local; convert the literal to the member's type. |
| `panic` on a message whose type comes from an opaque projection (`panic(c.m)` with `c: T`, a raw sum `panic(c.p + 1)`, or a local or conditional that carries the projection) | The checker judges direct text and raw results at the instance, but emission can still use the provisional type. An inferred local or conditional can also lose the projection's message judgment. The resulting C can fail to build. | Read the field in a concrete helper, or pass its value as a typed message parameter. |
| A failed `seekFile` or `fileLength` on `hosted-amiga` or `hosted-amiga-13` (a negative position, in a vbcc build or on a file opened for writing) (issue #256) | The call returns `false` or -1 and leaves the file at its position without an error state it did not already have, so a later `readFile` reads on. `vamos` shows the recovery for a vbcc build and for an m68k GCC build's file opened for writing; a GCC build's file opened for reading never reports a failed seek (issue #277). No FS-UAE gate fails a seek, so neither build is proven on a target. A stream that cannot seek at all (a console or pipe opened by name) may keep its error after a failed seek. | Reopen the file if a read after a failed seek misbehaves. |
| `seekFile` on a file opened for reading, in an m68k GCC build for `hosted-amiga` or `hosted-amiga-13`, to a position the file does not have (negative, or past its end) (issue #277) | libnix hides the failed DOS `Seek` and the call returns `true`, where the documentation promises `false`. Under `vamos` the file then sits at its end; on a real DOS it should stay where it was (not tested on a target). A vbcc build, and a GCC build's file opened for writing, return `false`. | Check the position against `fileLength` before seeking. |
| A vbcc build at `-O2` of `f64` code that divides a value by itself (`z / z` with `z = 0.0`) (issue #278) | vbcc folds the division to `1`, so the program prints `1` where `-O0` and m68k GCC print `nan`. | Build float code with m68k GCC, or keep the vbcc build at `-O0`. |
| `readFile` at the end of a file in a vbcc build for `hosted-amiga` (issue #279) | The call returns `0`, as at any end of file, but vbcc's C library writes `255` into the first byte of the buffer. An m68k GCC build leaves the buffer alone. | Use only the bytes the returned count covers. |
| A user function named like a standard-library `ffi` declaration (`func Write(n: i32): i32` in a program that imports `std.io`) (issue #238) | Accepted, but the library's own call to its `ffi` `Write` is emitted as a call to the user's function, so the C build fails. Other library `ffi` names (`Open`, `Read`, `Close`, …) can do the same. The fix belongs to the typed C printer after the IR boundary work. | Give the function another name. |
| A user `ffi` binding to a C library function the headers already declare, with a signature whose C spelling differs (`func strlen(s: cstring): usize;`) (issue #243) | Accepted on `host` and `hosted-amiga-13`; the emitted prototype conflicts with the header's declaration, and the C build fails. On `hosted-amiga`, where vbcc's headers define `strlen` as a macro, the binding reports `E11101` instead. On `freestanding` the same holds for the byte helpers the runtime defines itself (`memcpy`, `memset`, `memmove`, `memcmp`, `strlen`); a `memmove` binding linked libg's copy on m68k before the runtime defined `memmove`. | Bind it with the header's exact C types, or call it through a standard-library module. |
| A local inferred from an `ffi` function used as a value (`let g = abs;`) (issue #253) | The local is emitted with the function's return type, and the C build fails. | Annotate the local: `let g: func(i32): i32 = abs;`. |
| A value compared with itself (`x == x`), or `==`/`!=` between a signed and an unsigned operand (`a == b` with `i32` and `u32`) (issue #221) | Accepted, but the emitted C fails a strict build (`-Werror=tautological-compare`, `-Werror=sign-compare`); it builds without `-Werror`. | Convert one operand explicitly; drop a self-comparison. |
| A template placeholder of some operations on a member read of a type-parameter value (`let r = c.v << 1; println($"{r}");` with `c: C`; also `c.v * c.v`, `(x + 1) % c.v`) (issue #223) | Accepted, but the emitted C calls an undeclared `cl_text_unknown` and does not build. `c.v + 2` works. | Bind the result to a local with a declared concrete type in a concrete helper, or format the member itself. |
| A module-level array of 2^31 − 1 bytes with a fill initializer (`let g: u8[2147483647] = [; 0];`) (issue #180) | The compiler does not finish: the fill is expanded per element. | Allocate data that large at run time. |
| `T {}` in a generic body instantiated with an enum (`make<E>()`) (issue #181) | Accepted, but the emitted C names an undeclared `ClT`. | Pass the value in instead of building it from `T`. |
| A `\xHH` byte above `0x7F` or a `\0` in a string literal (`"\xE9"`, `"a\0b"`) (issue #347) | Accepted, and wrong at run time: a byte that is not valid UTF-8 becomes the three bytes of U+FFFD, and the view of a literal ends at its first `\0`, although a constant `len` counts the whole literal. | Build such bytes in a `u8` array. |
| A C trigraph in a string literal or template (`"a??=b"`) (issue #346) | The literal reaches the C compiler as written, and every profile compiles with `-std=c99`, which replaces trigraphs: the strict build fails, and a build without `-Werror` prints `a#b`. | Print the text in two parts, `"a?"` and then `"?=b"`. |
| A user function named like a runtime helper the compiler calls (`func cl_assert_fail(): void { }`; also `cl_string_ptr`, `cl_string_len`, `cl_cstring_len`, `cl_volatile_*`), in any module of the program (issue #348) | Accepted, and the compiler's own call reaches the user's function. A `cl_assert_fail` without parameters silently replaces the failure action, so the program runs on after a failed `assert`; another signature fails the C build. | Do not start a function name with `cl_`. |
| A function imported under the alias `main` in the module that is emitted last (`import { helper as main } from other;`) (issue #349) | Accepted, but the C entry point calls a function nothing declares, so the C build fails. | Import the function under another name. |
| A float literal too large for `f64` (`1e400`) (issue #350) | Accepted instead of reporting `E20004`; the emitted C holds `inf.0` and does not build. | Keep the literal in range. |
| A struct literal written through an import alias (`import { N as M } from n;`, then `M { w: 2, v: 1 }`) (issue #352) | Accepted, but the emitted C names an undeclared `ClM`, with the fields in source order, so the C build fails. | Import the struct under its own name for literals. |
| A fixed array of structs in the parameter of a function-pointer field (`struct A { f: func(B[2]): u8; }`), or behind a pointer or slice in a generic field (`struct A<T> { p: raw T; }` as `A<B[2]>`) (issue #353) | Accepted, but C needs the element type complete there, and the compiler does not order the definitions for it: the C build fails when the element struct comes later in the emitted order, which follows the struct names and not the source, or is the struct itself. | Pass a slice (`B[]`) or a pointer. |
| Two modules whose names differ only in `.` and `_` (`a.b` and `a_b`) in one program, or a module path and a name that meet (`module A.B; func c()` and `module A; func B_c()`) (issue #362) | Accepted, but both produce the same C symbols, so the C build fails. | Rename one module or function. |
| A module-level initializer that calls a lambda which reads a later binding of its own module (`let x: i32 = (() => k)();` before `let k: i32 = one();`) (issue #377) | Accepted, but `x` is initialized first, so the lambda reads `k` as zero. A module that a lambda names is initialized first. | Declare `k` before `x`, or read it outside the lambda. |
| A callable field of a binding whose name a module of the program shares, when that module exports a value of the field's name (`m.g(1)`, `module m; export let g: i32 = 4;`) (issue #368) | Accepted, but the emitted C names an undeclared `m` and does not build. | Give the binding another name. |
| A function imported under the name of an `Array` method (`import { other as push } from o;`, then `xs.push(3)`) (issue #369) | Accepted, but the call goes to the imported function and the C build fails. | Import the function under another name. |
| A store to a field of a slice element whose index has a side effect (`ds[next()].n = 4;`, `ds[i++].n += 1;` with `ds: D[]`) (issue #381) | The compiler stops with an internal error. | Put the index in a local first. |
| A divisor that the C compiler folds to zero (`a / (b - b)`, `a / (b * 0)`) (issue #382) | Accepted, but the strict C build fails (`-Wdiv-by-zero`). | Compute the divisor in a local first. |
| `handle Library` first named in an `ffi` declaration, on the host (issue #383) | Accepted, but the strict C build fails: nothing declares `struct Library` before the prototype. | Build for `hosted-amiga`, or give the handle another name. |
| An exported function used as a value by its full path when an enum of the using module has the path's first name (`enum Mode { low }`, `module Mode.low; export func high(): i32`, then `let f = Mode.low.high;`) (issue #387) | Accepted, but the strict C build fails with an undeclared `__cl_undeclared_…` name. The call `Mode.low.high()` works. | Import the function: `import { high } from Mode.low;`. |
| A module that a module-level initializer reaches only through the type of a value (`let x: i32 = b.mk().size();`, where `size` belongs to a third module) (issue #379) | Accepted, but the third module is not initialized first, so its bindings read as zero: chapter 10 counts the modules an initializer names. | Import a name of that module. |
| A view of a temporary that leaves its statement through one of these (issue #370): an expression lambda (`(p: str) => view(own(1))`), a conditional a local keeps (`let v = on ? view(own(1)) : p; return v;`) or a conditional of two calls that return a struct, an element of an array of views (`arr(own(1))[0]`, `let v = [view(own(1)), p][0];`), an array of views in a returned struct's field (`mk(own(1), 5).v`), a call through a function value or a closure (`q(view(own(1)))`), a generic function's parameter of a type parameter (`w<str>(own(1), 1)`), a `String` parameter that the result views, `slice(bytes(own(1)), 1, 3)`, `boxNew` of a struct that holds the view, or a second local across a loop iteration (`w = v; v = own(1).view();`). Without leaving: a struct made from a field of a temporary (`let h = mk(mkO(1).s, 1);`) | Accepted, although the temporary is released first: a later read is a use-after-free. Other calls, conditionals and struct results are rejected with `E10030`. A `raw` result is never judged. | Return or keep an owned `String`. |
| A returned struct that can hold a view or a `cstring`, from a call that gets a temporary for a view parameter (`return mk(own(1), 1);`), when the called function does not keep the view | Rejected with `E10030`: the check does not look into the called function. | Bind the temporary to a local whose view the caller may keep, or pass a view of a parameter. |
| A call that takes and returns an owned temporary, behind `&&` or `\|\|` in a loop condition (`i > 0 && len(same(own(1))) > 0`) (issue #371) | Accepted, and the temporary is never released (a leak). | Compute the value in the loop body and `break`. |
| A view of a fixed array of owned values that another call returned (`let v = first(mkArr());`) (issue #372) | Accepted, and the array is never released (a leak). | Bind the array to a local first. |
| A `[borrow s]` capture of a local that was moved before (issue #373) | Accepted instead of reporting `E10020`; the lambda reads an empty value. | Do not capture a moved local. |
| `null` for a nullable view parameter of a capturing closure in a generic body (`f(null)` with `F: func(str?): i32`), or a generic library function called by its full name with inferred type arguments in a module initializer (`std.mem.get(…)`) (issue #375) | Accepted, but the C build fails. | Pass a `str?` local that holds `null`; import the function. |
| Type arguments on an intrinsic imported under another name (`import { slice as cut } from std.mem;`, then `cut<i32>(a, 0, 2)`) (issue #375) | Rejected with `E10300`. | Import it under its own name. |
| A dot call whose method only the module of the receiver's type exports (`v.h()`), in a program where another module declares an unrelated function of that name with another parameter mode (issue #376) | The call is judged with the mode of the unrelated function: a valid program is rejected (`E10020`), or its C does not build. | Import the function, or give the unrelated one another name. |

The enum member policy uses the target ABI layout for `sizeof`, so an enum
member's emitted value agrees with the runtime C `sizeof`. A value-position `const` that reads
`sizeof` still stays a runtime place; only a constant context folds it.

## 8. CI is host-only

The GitHub Actions workflow runs `./spec/check.sh` and `cargo test --workspace` on an Ubuntu
runner. Tests that need `m68k-amigaos-gcc`, `vamos`, FS-UAE, an X display, or Kickstart ROMs skip
themselves when the toolchain is absent. `make verify` remains the local acceptance gate that
exercises the Amiga and freestanding legs.

## 9. Benchmark instruction counts are guest CPU counts, not cycle counts

`make bench` measures the m68k dynamic instruction count with a streamed
`vamos --instr-trace` run and subtracts a calibration program's fixed startup
count. This measures guest CPU instructions, not bus cycles, memory stalls, or
Amiga library internals that `vamos` emulates in Python. FS-UAE 3.1.66 has no
stable headless cycle counter, so a cycle-accurate comparison is not part of
the gate. Host wall time is recorded and displayed but is advisory: its
run-to-run spread is often tens of percent, while the instruction and
section-size metrics are deterministic.

## 10. v1.1 surface limits

These limits belong to the v1.1 `Box<T>`, ordinary `freedBy` deleter, and
C-hook trampoline surfaces.

| Area | Limitation | Workaround |
|---|---|---|
| `Box<T>` allocation | An allocation failure uses the `E1` trap; `Box<T>` itself is not nullable. `Box<T>?` is an optional slot, not an allocation result. | Check an allocation through a nullable API before boxing, or accept the trap. |
| `Box<T>` moves | A boxed value cannot be moved out of its box. | Use `boxSet` to replace it or `boxWith` to lend it. |
| `Box<T>` FFI | A direct Box FFI crossing is `E10105`. | Use `boxWith` or a concrete C-facing struct. |
| `Box<T>` freestanding | The freestanding profile has no heap and rejects Box (`E11200`). | Use `host` or `hosted-amiga`, or a plain value/raw pointer. |
| `Box<T>` name | A user type declaration named `Box` shadows the built-in. | Use a different name. |
| `Box<str>` | Only `static str` elements are accepted; a plain `str` element is `E10227`. | Box an owner or use a `static str` literal. |
| Ordinary deleters | An ordinary `freedBy` deleter is resolved module-scoped; a cross-module candidate must be `export`ed. v1.1 accepts only a **top-level `ffi` `take` release** in the deleter body; ordinary forwarding (`relay(w)`), borrow-only calls, releases nested in `if`/loop/`defer`/block, and dot-call releases (`w.release()`) are `E10102`. | Declare the deleter in the handle's module, export a cross-module one, and call an `ffi` release declared `take` in a direct expression statement. |
| Hook lifetime | A C hook is synchronous. The environment is a caller-stack node, never a heap allocation; a C callee that stores the callback violates the contract. | Keep the callback inside the C call; the no-live-node case faults `E11215`. |
| A `host` fault after the reader of a piped stdout has exited | The runtime flushes stdout before it writes the fault line, so a closed pipe ends the program with `SIGPIPE` (exit 141) and the `panic:` or `error CODE:` line does not reach stderr. A program whose stdout buffer was already flushed ended the same way before. | Keep the reader open until the program ends, or read the exit status. |
| Hook after-return aliasing | A stored capturing callback invoked during a later invocation of the same lambda site finds the newer environment because one plain C function pointer identifies the site. | Do not store callbacks across calls; a strict per-invocation token is not part of v1.1. |
| Hook generics | A capturing hook inside a generic function body is `E10400`; a per-instance trampoline is not part of v1.1. | Move the hook into a non-generic function. |
| Hook signature set | Views, slices, fixed arrays, borrowed move-only structs, and fixed-array returns are `E10210`; a function-pointer callback return is also rejected because the `ffi` prototype cannot spell it. | Use scalar, `bool`, enum, `raw`, `cstring`, handle, non-generic struct, or function-pointer parameters; return a scalar, enum, `raw`, handle, or non-generic struct. |
| Hook capture/move | A capturing hook that borrows a binding the same call moves is `E10030`. | Copy the value into the callback before the call, or move the callback before the `take`. |
| Hook symbol names | An `ffi` declaration that spells a hook trampoline, wrapper, or `cl_hook_env_*` helper the program emits is rejected with `E11101`; one the program does not emit is legal and would meet a helper a later edit adds. | Avoid declaring an `ffi` symbol with the `cl_hook` prefixes. |
| Box helper names | An `ffi` declaration that spells a `cl_box_alloc__<key>` or `cl_box_drop__<key>` helper the program emits is rejected with `E11101`; one the program does not emit is legal and would meet a helper a later edit adds. | Avoid declaring an `ffi` symbol with those prefixes. |
| Drop helper names | An `ffi` declaration that spells a `cl_drop__<key>` or `cl_drop_arr__<key>` helper the program emits is rejected with `E11101`; one the program does not emit is legal and would meet a helper a later edit adds or a larger type needs. | Avoid declaring an `ffi` symbol with those prefixes. |
| Releasing a deep recursive structure (a `Box<Node>?` list, an `Array<Node>` tree) | Each node's drop calls the drop of the nodes it owns, so the C stack used while the structure is released grows with its depth: a list of a few hundred nodes can overflow the 4 KB stack a Shell command gets unless `stack` raises it (a 1,000-node list did, at `-O0` and `-O2`; 200 nodes fit). | Keep recursive structures shallow, or raise the stack before running the program (`stack 65536`). |
| Box in a C-facing struct | `E10105` rejects a Box at the top of an FFI type (and inside raw/array/function types), but a non-generic struct with a Box field crosses by value; the C side then owns a Box it cannot release. | Keep Box fields out of structs that cross the FFI boundary. |
| `boxWith` capture-lend | The callable-bound `boxWith` path shares the pre-existing borrow-checker hole where a callback borrows a box and mutates it through another capture during the call; the read can use freed storage. This is the same pre-existing capture-lend defect recorded in the v1.1 findings ledger, not a new Box rule. | Do not mutate a box through one capture while another capture reads it during the same callback. |

## 11. DX tooling limits

| Area | Limitation | Workaround |
|---|---|---|
| LSP navigation | Rename, formatting, references, and workspace symbols are not implemented. | Use the implemented hover, definition, completion, and document-symbol features. |
| LSP workspace | The index reads at most 2000 `*.clo` files, and one request analyzes at most 256 files. | Open the file directly or keep unrelated programs in separate roots. |
| LSP analysis | A file is parsed and type-checked on each request; there is no incremental cache. | Small workspaces are the intended scope. |
| LSP code-generation diagnostics (issue #255) | The server does not run code generation, so the `E11101` `ffi` clashes it reports (a runtime or generated symbol, or a header macro such as `AvailMem` on `hosted-amiga`) appear only from `clc` and `clorraine`. | Build once to see them. |
| Installer integrity | The Linux and Windows installers verify the CLI archive against its pinned size and SHA-256, and the rc24 toolchain download against its pinned size and SHA-256. The VS Code extension is installed from the Visual Studio Marketplace by its ID, so it is trusted through the Marketplace and VS Code, not through a pinned hash. The installer script itself is checked only if you check it. | Verify `install.sh` or `install.ps1` against the release `SHA256SUMS` before running it. |
| VS Code tests | The extension tests need Node.js 22+ on the host and are not part of `make check` or the host CI job. | Run `make vscode-check`. |
| `--doc` | It documents top-level declarations only; struct fields, enum members, and nested items have no separate entries. Related links resolve a type through the referring module’s imports, then the first input module that declares it; an aliased or qualified reference to a same-named type in another module can point to the wrong page. | Read the source for member-level detail; use unambiguous type names across input modules. |

## 12. Constant-array data templates

| Area | Limitation | Workaround |
|---|---|---|
| Eligible constant arrays | A module-level or function-local `let` fixed array becomes one read-only template plus `memcpy` only when it has one extent, a 2- or 4-byte non-float scalar leaf, a complete explicit list of guard-free constants, at least 16 elements and 64 bytes, and no `volatile`. A local table uses a block-scope `static const`; the copy runs at the declaration's position, including inside a loop. An element target with a run-time or unknown index keeps the stores. Module `const` lists (`E10224`), short/empty lists, fills, multi-extent arrays, and struct/view/float elements keep the per-element stores. | Put the table in a module-level or function-local `let` with a full list, or accept the store form for the other shapes. |
| 1-byte tables | `i8`/`u8`/`bool` tables keep the stores: the measured template cost is +55/+107/+211 instructions at 64/128/256 bytes, above the 1% guard; at `u8[256]` the template also saves only 336 `.text` bytes. GCC already packs adjacent byte stores. | Use the store form for byte tables; a wider element may qualify. |
| Short/empty lists | A list shorter than the extent keeps the stores. The declaration zero-fills the whole local at function entry, but a loop re-entry re-runs only the listed prefix, so an omitted tail can keep a value written on the previous iteration. The frozen spec does not state a tail policy for a short list without a fill. | Use a fill form (`[prefix; value]`) when the tail must be reset on every execution, or keep the declaration outside the loop. |
| Freestanding | The freestanding runtime `memcpy` is a byte loop; multi-byte module-level and function-local tables keep the stores there. | The optimization applies to `host`, `hosted-amiga`, and `hosted-amiga-13`. |
| 2–5 KB 4-byte tables | The template is a code-size-only change in this band: at `i32[1024]` it is +63 instructions (+1.18% in an init-dominated run) and +41 instructions (+0.4% in a scan workload) for -6,148/-6,044 `.text`; at `i32[1280]` it wins both. The 1% guard applies to scored benchmarks. | Use the scored `lookup` scale for a both-metric win, or accept the code-size trade. |

## 13. Release build symbols

| Area | Limitation | Workaround |
|---|---|---|
| Release programs | Programs built by `clorraine build --release` on Linux host, `hosted-amiga`, or `hosted-amiga-13` are optimized, section-GC'd, and stripped; function names are absent from the artifact. Freestanding and non-Linux host release builds, and a Linux host build whose C compiler's linker rejects `--gc-sections`, use the plain `-O2`/`-Os` line: no section collection and no strip, so they keep symbols. | Build without `--release` for a symbol-bearing artifact; use the release build for size and the debug build for diagnosis. |
| Size mode | `clorraine build --size` / `run --size` compiles with `-Os` and the same release processing as `--release`. It is opt-in because the trade is workload-dependent: on the current scored suite the m68k `.text` is roughly neutral after section GC, host `.text` falls by up to about 12%, and the net instruction count can improve (`matrix` −7.9%) or regress (`moves` +31.3%, `strings` +0.3%). `--release` remains the `-O2` line; the default build stays debug. | Use `--size` only when artifact size matters more than speed, and re-measure the workload. `--release` and `--size` cannot be combined; `emit` rejects both because the emitted C is identical. |
| Link-time collection | `--gc-sections` removes unreachable runtime/shim sections, including the unused libnix `__amigapath`/`environ` constructor objects and their init entries. No current standard-library API observes that state. | If a future API needs environment or path state, add a targeted keep and re-run the flag audit. |
| Host attribution | The host release-binary reduction includes symbol removal; scored host `.text` falls 19.7–59.9% (calibration falls 80.2%), while the file size falls 20.6–36.5%. | Compare `.text` for code size and the stripped file for the shipped artifact. |

## 14. Linux installer (developer preview)

v1.5.0 is a developer preview, published as a GitHub prerelease for Linux
x86_64 and Windows 11 x64 (section 16). One command installs the CLI, the rc24 toolchain, the VS Code extension,
and a starter project; see [Linux CLI](linux-cli.md).

- **Host floor.** Linux x86_64 with glibc 2.38 or newer. Ubuntu 24.04 is the
  minimum baseline; Ubuntu 22.04 cannot run the rc24 host tools.
- **Toolchain.** The supported pin is AmigaPorts `m68k-amigaos-gcc` v16.2-rc24.
  The installer downloads it from AmigaPorts; Clorraine does not bundle, mirror,
  or redistribute it. Other versions are rejected by `setup`.
- **Emulator host.** FS-UAE 3.2.0 or newer. Ubuntu 24.04's `fs-uae` package is
  3.1.66, below the requirement.
- **Guest media.** A licensed 512 KB Kickstart 3.1 A1200 ROM for
  `hosted-amiga` runs (`--kickstart`), and a licensed 256 KB Kickstart 1.3 ROM
  for `hosted-amiga-13` runs (`--kickstart13`). KS3.0 is untested. A plain 1.3
  image must name Kickstart 34.x; an encrypted Cloanto image cannot be read
  without its key, so its version is not checked and FS-UAE boots whatever it
  holds. FS-UAE's built-in AROS can boot manually, but it is not a supported
  path and the CLI does not launch it.
- **Emulator runs.** `run --emulator` ends a run after 90 seconds, Amiga boot
  included, and boots straight into the program without Workbench. Programs
  that run until reset, such as the showcase demos, are watched in the browser
  player instead. `-p hosted-amiga` boots an A1200 with Kickstart 3.1, and
  `-p hosted-amiga-13` an A500 with Kickstart 1.3: FS-UAE's A500 model, a
  68000 with OCS, 512 KB of chip RAM, and 512 KB of slow RAM. A program that
  needs the slow RAM runs there but not on a stock 512 KB A500. The
  `hosted-amiga-13` emulator run is a breaking change from earlier releases:
  `--kickstart`, `CLORRAINE_KICKSTART`, and the remembered `kickstart=` apply
  only to `hosted-amiga`, so an A500 run needs `--kickstart13` or
  `clorraine setup --kickstart13 PATH`.
- **Editor.** The installers install the VS Code extension from the Visual
  Studio Marketplace. VS Code (Microsoft's build) is the supported editor;
  VSCodium and other editors that use Open VSX cannot install it; an Open VSX
  listing is not planned. An
  extension installed by the v1.2.0 installer is pinned and never updates on its
  own; rerunning the installer reinstalls it from the Marketplace.
- **Platforms.** Windows is covered in section 16; macOS is on the way; WSL,
  Remote-WSL, and ARM hosts are not claimed.

## 15. Hosted-Amiga exit cleanup and Ctrl-C limits

On `hosted-amiga` and `hosted-amiga-13`, the runtime releases every OS resource it handed to the
program on every exit: a normal return, a runtime fault, a panic, a worker fault, or Ctrl-C.
Drops are still skipped on a fault, panic, or break. The limits are:

- **Breakable waits only.** Ctrl-C ends window, GadTools, AppMessage, and AmigaGuide waits, the
  timer wait, generic device I/O, task joins, `waitSignals`, `audioStop`, the serial, parallel, and
  printer reads and writes, and `delayTicks` (after its current slice of at most 10 ticks). These
  stay unbreakable, because each blocks inside the OS on a wait the runtime cannot join: the
  Intuition requesters (`AutoRequest`), the ASL requester (asl.library has no abort call before
  V44), `showAlert`, and the clipboard. A blocking socket call is ended by bsdsocket.library's own
  break mask, which defaults to Ctrl-C: the call returns -1 and the program carries on, without
  `***Break`. The `sdk-a500-fault-cleanup` gate presses
  Ctrl-C during a timer wait and a `waitSignals` call; the break in `audioStop`, the device
  transfers, and `delayTicks` is pinned in the runtime's source only, not proven on a target.
  libnix notices a break only at its next stdio read or write; a program that does none exits
  normally and leaves the break pending for the Shell.
- **Aborting device I/O.** A break during device I/O aborts the request and waits for it to come
  back. A device that cannot abort the command finishes it first, so the break is delayed.
- **Where Ctrl-C comes from.** From the keyboard, a program started from a Shell receives Ctrl-C
  only through the console window that started it; a key pressed in the program's own Intuition
  window or console unit is not a break. The `Break` command sends the same signal.
- **Chip state.** The runtime restores three pieces of chip state it changes: the sprite collision
  register, the screen sprite flag, and the raster DMA the native display turns on when it was off
  (freeing the display turns that one bit off again). It leaves the rest of `DMACON`, and writes a
  program makes through `std.amiga.custom`, as they are. `setDma` writes only the copper DMA bit
  (`COPEN`): on an emulated A500 (FS-UAE) with Kickstart 1.3, `DMACONR` reads it off, on, off around `setDma(true)` and
  `setDma(false)` with every other DMA control bit unchanged. The raster restore, like a failed
  `layerBeginUpdate` ending with `EndUpdate(FALSE)`, is pinned in the runtime's source only, not
  proven on a target: no gate starts with raster DMA off or makes `BeginUpdate` fail.
- **Faults in interrupt context.** A runtime fault or panic inside an interrupt handler is not
  printed there: the runtime stops calling that handler, and the main task reports the line and
  exits with code 20 at its next breakable wait, `delayTicks` (after its current slice of at most
  10 ticks), or `waitVBlank`. A main task that
  busy-loops without reaching one keeps running until it does or until it exits, when the line is
  printed with the program's own exit code. Only the first such fault is reported, and a panic
  message longer than 120 bytes is cut there.
- **The starting directory.** `setCurrentDir` keeps the directory the program
  started in and restores it on every exit, so the Shell that started the
  program is left where it was. This is checked on Kickstart 1.3 for a normal
  return, a fault, and Ctrl-C, from `SYS:S`, by comparing the name and the lock
  identity of the Shell's directory before and after. A
  program started from Workbench takes the same path but has no gate run.
- **Device I/O and DMA.** Trackdisk-class reads and writes transfer by DMA
  below Kickstart 2.0, which reaches only chip memory, and
  `trackdisk.device`'s raw reads and writes (`TD_RAWREAD`, `TD_RAWWRITE`, and
  their `ETD_` forms) do on every version. `deviceSetBuffer` allocates chip
  memory in those cases, and `deviceDoIO` copies a buffer outside chip memory
  through a chip copy and back. Other commands are not copied at 2.0 and
  later: a Zorro II DMA driver on a 32-bit machine that DMAs into a buffer it
  cannot reach (`MEMF_24BITDMA`) needs suitable memory from the caller. That
  is a design limit; the runtime cannot tell such a driver from the name. The
  raw-command copy at 2.0 and later is checked by source tests only; the
  target gate reads through `CMD_READ` on Kickstart 1.3.
  A command whose device keeps the data pointer after the request completes
  (an input handler, for example) is outside the safe surface: the caller's
  buffer can be freed later, and below 2.0 the chip copy is freed at once. A
  Ctrl-C during a bounced request frees the copy after the request is reaped;
  that path has source-order tests only.
- **Messages held by another program.** A message the program sent that another task still holds
  at exit, and the reply port it names, stay allocated so the late reply lands in valid memory.
  The kept port is made private and silent first. Foreign messages still queued on a program port
  are replied before the port is deleted; ARexx commands are replied as failed (`RC_FATAL`).
- **Target evidence.** The A500/Kickstart 1.3 gate (`make sdk-a500-fault-cleanup`) observes the
  interrupt-server, display, window, font, device, worker-fault, and current-directory paths,
  and Ctrl-C in the timer wait (two probes) and in `waitSignals`. The exec and DOS kinds (locks,
  ports, messages, library opens) and the 2.0+ utility kinds are checked under `vamos`. The optional-suffix kinds, Ctrl-C in the
  other waits, the foreign-message drain, and the kept-port path have source-shape tests only. On
  Kickstart 1.3 the diskfont.library open count did not move after a leaked open (graphics and
  intuition were not measured), so the release of library bases the runtime opened is checked
  under `vamos`.
- **Nested exits.** When a release itself faults during the exit, libnix runs its exit list again
  and the runtime finishes the remaining releases. This relies on libnix `exit`; the vbcc leg is
  build-only and makes no runtime claim.

## 16. Windows installer (developer preview)

Windows support starts with v1.3.0. One PowerShell
script installs the CLI for the current user and, with approval, the rc24
toolchain, FS-UAE, the VS Code extension, and a starter project; see
[Windows CLI](windows-cli.md).

- **Host floor.** Windows 11 x64 with Windows PowerShell 5.1 (64-bit). Windows
  10 prints "untested" and continues; PowerShell 7 is untested; ARM64 and
  32-bit Windows are refused.
- **Execution policy.** The installer runs with a one-time, process-scope
  bypass. A policy set by Group Policy takes precedence over the bypass. A
  browser-downloaded script needs `Unblock-File` only when it is run without
  the bypass. Clorraine never changes the policy permanently.
- **Administrator step.** Installing rc24 runs its setup elevated once, into
  `C:\ProgramData\Clorraine`; declining the UAC prompt keeps the CLI.
- **Host compiler.** PC builds need GCC (w64devkit or MSYS2 UCRT64) or
  `CLORRAINE_CC`. Clang cannot build debug programs: the emitted C is not yet
  warning-free under Clang's `-Werror` (#151).
- **Toolchain folder.** The rc24 compiler splits its own library path at a
  space, so its root must not contain one; `clorraine setup` refuses such a
  root, and the installer uses `C:\ProgramData\Clorraine`.
- **SSH logons.** The rc24 compiler does not start from an SSH logon; run the
  CLI in the signed-in desktop session.
- **Paths.** Network-share (UNC) workspaces, paths longer than 260 characters,
  and a temporary-folder path (`%TMP%`, normally the same as `%TEMP%`)
  containing a comma are not supported.
- **Signing.** The binaries and scripts are not code-signed; SmartScreen or
  Defender may ask before the first run.

## 17. Screen text clipping

`drawText` draws on a screen's own RastPort, which has no layer to clip it, so
the runtime measures every character from the font and clips at the screen's
edge itself. Text that fits takes the plain `Text()` call; text partly outside
is rendered into a small chip-memory raster and copied for the visible part.

- A **color font** (`FSF_COLORFONT`) that does not fit on the screen completely
  draws nothing.
- Text whose visible run is wider than the screen plus 512 pixels, or wider
  than 1008 pixels on graphics.library before V36, draws nothing; so does a
  clipped draw when the raster cannot be allocated in chip memory, and a string
  whose pen position would move more than 2^28 pixels.
- The measurement follows the font's own kerning and spacing tables, as
  `Text()` does. It is proven on Kickstart 1.3 with the ROM topaz font only;
  right-to-left (`FPF_REVPATH`) and kerned disk fonts are measured by the same
  rule but have no target run.
- `textWidth` measures in chunks so a width beyond graphics' 16-bit
  `TextLength` result stays exact; this is proven on Kickstart 1.3 with the
  ROM topaz 8 and the proportional diamond 12 from the Workbench disk. The
  chunk size follows from the font's widest advance, read from its space and
  kern tables; right-to-left and kerned disk fonts use the same bound but
  have no target run.

## 18. Interrupt servers never claim an interrupt

`addHandler` and `addPortHandler` install servers that always leave the
interrupt unclaimed, so the system's servers after them on the same chain
always run. The ports handler therefore runs on every level-2 interrupt that
no higher-priority server claims (expansion cards, and the CIA-A interrupts the
CIA-A server passes on); it cannot claim the interrupt for its own hardware and
must be short. The A500/Kickstart 1.3 and A1200/Kickstart 3.1 gates run a
test-only fixture whose servers sit below the program's and count every pass
that reaches them.

## 19. Graphics: blitter waits, captures, and sprites

- **Unclipped fills and lines.** `fill` and `draw` draw on the screen's own
  RastPort, which has no layer to clip them, so coordinates outside the
  screen's bitmap may write outside it (issue #264). Their contract, in the
  standard library and spec appendix-stdlib §9, is that the caller keeps them
  inside the screen; `windowFill` and `windowDraw` are clipped by the window's
  layer. Not proven on a target.

- **Blitter waits.** `layerFill`, `layerClear`, `layerText`, `layerMove`,
  `layerSize`, `newLayer`, and `freeLayer` return after the blitter has
  finished, so a CPU read of the same bitmap sees the result, and a bitmap
  freed after its layer is not still being written. The regression check is
  the shim's source shape (`amiga_protocol_impl_test`), which fails without
  the waits. The target gate (`make sdk-a500-fault-cleanup`, Kickstart 1.3
  only) confirms the behavior after the fix with its `last`, `same`, `move`,
  `size`, `new`, and `free` fields, but none of them has been shown to fail
  without the waits: a blit may finish before the probe reads the bitmap,
  and `last` and `same` also passed before the first wait was added. The backfill that
  Kickstart 2.0 and later add to these calls (`newLayer`, `freeLayer`, a
  `layerMove` that uncovers the screen, and a `layerSize` that grows the
  layer) is covered by the same wait but not run on target.
- **Captures.** `saveScreen` and `savePublicScreen` wait for the blitter once
  and then write the planes with DOS I/O. They hold the drawing queued before
  the call; another task drawing on a public screen during the write can show
  in the file. The palette is read through graphics.library (`GetRGB32` on
  V39 and later, `GetRGB4` before); the A600/KS2.05, A1200/KS3.0, and
  A1200/KS3.1 gates assert the default four colours before comparing their
  goldens.
- **Sprites.** A sprite is blanked, and a frame passes, when its screen closes
  or `spriteDetach` runs; freeing a sprite frees its channel, then waits a
  frame before its images go. On Kickstart 3.1 a test program measured the
  freed channel pointing back at graphics' own null sprite, both when the
  screen is still open and when it closed first. On Kickstart 1.3 the channel
  pointer is not observable that way; the free order rests on source-order
  tests, and the A500 walker and `sprite-close` probe are regression guards
  (they passed before the fix too).

## 20. Classic menus

Menus built with `addMenu`, `addMenuItem`, and `addMenuItemKey` are laid out
from the screen's font: headers side by side, items one line apart with one
shared width, and a command-key column when an item has a key. A header that
would end past the screen's width is refused (`addMenu` returns -1), and so is
an item whose drawn menu box would pass the screen's right or bottom edge. The
limits:

- **Menu label pens are proven on Kickstart 1.3 custom screens only.** Item
  labels are drawn in the screen's DetailPen on the BlockPen box Intuition
  fills a classic menu with. The A500/KS1.3 gate captures this on an
  `openScreen` screen; Kickstart 2.0+ and Workbench screens follow the same
  rule, but no gate captures a menu there.
- **No submenus, checkmarks, or toggles.**
- **A header that ends within the bar's border of the screen's edge** can be
  drawn slightly clipped in the title bar; the refusal measures the header
  from the bar's origin.
- **The item refusals are conservative.** They count the bar's and the menu's
  borders on both sides, so an item can be refused a few pixels before its box
  would really reach the edge. The right-edge refusal and the bar refusal are
  checked on Kickstart 1.3 by the fault-cleanup gate; the bottom-edge refusal
  has source tests only.
- The layout is proven on Kickstart 1.3 with the ROM topaz fonts (the GUI gate
  boots with the 60-column topaz 9, the fault-cleanup gate's Workbench with
  topaz 8).

GadTools gadget lists attach, draw, and remove every gadget the program adds;
a build that fails part-way frees what it created and can be retried.

Sizable Workbench windows (`openWorkbenchWindowSizable`) need Kickstart 2.04
(V37) or later and return null below it, on 1.3 too. A refresh is acknowledged by the runtime before
`EVENT_REFRESH` reaches the program, so the program redraws the whole window,
not only the uncovered part. The GadTools event calls (`gadgetWaitEvent`,
`gadgetPollEvent`) never deliver `EVENT_REFRESH`: they refresh the gadgets
themselves, and a program's own drawing in an uncovered part of a sizable
GadTools window is not repainted. Use `waitEvent`/`pollEvent` for a window
whose drawing must survive being covered.
The A1200/KS3.1 gate proves the refresh after another window uncovers part of
the window and the resize event after `SizeWindow`; a resize by dragging the
sizing gadget, and Kickstart 2.0x, have no gate run.

In the A1200/KS3.1 Workbench gate, the asynchronously started resize probe
stalls in about one run in six: a `Delay` that never returns, or a task that
Intuition has signalled and that never runs again (#242). A plain C twin of
the probe, built without the Clorraine runtime, stalls at the same rate, so
the cause lies in the emulated system or the harness, not in Clorraine; it is
not known yet. The gate retries a run that does not finish once, in a fresh
emulator, and keeps the first attempt's diagnostics.

## 21. The Kickstart 1.3 build compiles against 3.2 headers

The SDK image's `ndk13-include` tree, which `hosted-amiga-13` builds use, carries
NDK 3.2 headers; 1.3-era (V34) headers are licensed NDK content the image does
not ship. The 1.3 build therefore checks that the code compiles, not that it
uses only 1.3 names: a 2.0+ function, flag, tag, or structure in the shared
runtime would still compile for 1.3. This is a design limit of the toolchain.

The boundary is held instead by `compiler/tests/kickstart13_shim_impl_test.rs`,
which fails when a function body in the shared shim uses a listed 2.0+-only
name (or a function the shim prototypes itself because the 1.3 headers lack
it) outside a reviewed function whose body carries the version guard, and by
the A500/Kickstart 1.3 gates. A 2.0+ name the list does not hold, or one used
at file scope, is not caught; the list covers the calls, structures, and tags
the shim's areas use.
Spellings that 2.0 only renamed (`IDCMP_*`, `WFLG_*`, `MEMF_ANY`) keep their 1.3
values and are allowed.

## 22. Front-end nesting limits

The parser bounds source nesting, so the compiler and the language server
cannot overflow their stack on deeply nested source. The two nesting limits
and the stack reservation are design limits with no issue: the bounds stay
after the recursive stages change. The other rows cite their issues.

| Limit | Effect | Guidance |
|---|---|---|
| Source nesting deeper than 1,024 levels | `E20009`, once per file; the compiler drops the file, and the language server keeps the tree up to the limit. Each parenthesis, operand, argument, element, field initializer, `?:` arm, statement with its block, element of an operator or postfix chain, `else if` arm, and nested template is one level; the function body is level 1. | Split the construct: bind parts to `let` locals, move code into helper functions, or use `switch` for a long `else if` chain. |
| Written types deeper than 64 levels (`W<W<…<i32>…>>`) | `E20009`. The outermost type is level 1; each type argument, array element, `raw` target, and function parameter or result is one more. | Name an intermediate struct instead of nesting type arguments. |
| The compiler thread's stack | `clc`, `clorraine`, and `clorraine-lsp` reserve 512 MiB of address space for the compiler thread (four times the deepest accepted input's need on a debug build). What the type questions and drops still do recursively is bounded twice: by the nesting limits (source nesting, 64-level written types, 96-level instances) and by the drop-helper depth (an inline drop follows at most 32 nested fields before it calls a helper). The questions the compiler asks about a chain of struct declarations, their definition order, and their drops do not recurse along the chain, so a 100,000-struct chain compiles on 8 MiB of stack. A chain of `const` declarations whose initializers are plain arithmetic folds in dependency order with an explicit work list, so a 30,000-constant chain compiles on 2 MiB of stack (the next row names the initializers that still recurse). Memory is committed only as the stack grows, but an address-space limit (`ulimit -v`) or strict overcommit below the reservation makes the binary exit with `error: cannot start the compiler thread: <reason>`. | Raise the address-space limit, or allow overcommit. |
| Tens of thousands of module-level `const` or `let` bindings (issue #200), and a long chain of constants through enum members that read another enum's members, or through `sizeof` and enum members at all (issue #193) | Ordering the globals for initialization takes time quadratic in their number, chained or not: 30,000 constants take about 75 s on a debug build and 12 s on a release build. A constant whose initializer is a literal, an operator, a cast, a name of another constant, an enum member, `sizeof`, `offsetof`, or `len` folds in dependency order on bounded stack, but an enum member whose value reads another enum's member still folds that chain recursively, so a long enum-to-enum chain uses compiler stack per link. A long chain through `sizeof` or enum members also compiles slowly: each fold builds its own folder and enum caches. | Keep the number of module-level bindings to a few thousand; compute long sequences in a function or a constant array. |
| Deeply nested emitted C on vbcc (issue #50) | vbcc rejects emitted C nested deeper than 128 blocks (C99 guarantees 127), for example a 200-arm `else if` chain; m68k GCC and host GCC accept it. | Build such programs with m68k GCC, or flatten the chain into a `switch` or smaller functions. |
| Deeply nested emitted C on clang (issue #50) | Clang's default bracket depth is 256 (`-fbracket-depth`), so an expression nested deeper than that within the 1,024-level limit can fail a clang build. This is clang's documented default; it is not run in the gates. | Pass `-fbracket-depth=1024` to clang, or use GCC. |

## 23. Instantiation limits

Generic code is instantiated once per distinct set of type arguments. These
bounds keep that finite; they are design limits with no issue.

| Limit | Effect | Guidance |
|---|---|---|
| Instance type arguments deeper than 96 type levels, or holding more than 1,024 type nodes together | `E10305` at the call, the field, the statement, or the function declaration whose instance passed the bound. Any one type a program can write (64 levels) instantiates, and wrapping recursion still gets 32 levels of growth first; but a written type inside a generic body or field adds its depth to the type argument's, so `W<…60…<T>…>` instantiated with a 60-level argument passes the bound. | Do not wrap a type parameter on each recursive call; recurse on a fixed type, or on a counter. |
| More than 4,096 function and struct instances in one program | `E10305` at the instance that would pass the count. The corpus, the examples, and the benchmarks use at most four. | Use fewer distinct type arguments, or a non-generic helper. |
| `sizeof` or `offsetof` of a generic instance whose layout counts more than 4,096 generic instances (the instance itself plus, along every path, the generic instances it holds by value; a branching generic chain `X_k<T> { a: X_{k-1}<A<T>>; b: X_{k-1}<B<T>>; }` reaches it at 9 levels), or of an instance whose type arguments stored inline pass the 96-level or 1,024-node bounds (an argument held only behind `raw`, `Box`, a slice, a function type, or `Array` does not count) | `E10224` ("expression is not constant") at the `sizeof`: the size is not computed. The count depends only on the type and bounds the work, so a branching generic chain cannot make it exponential. | Measure a smaller instance or a named non-generic struct. |
| An inferred self-call whose type argument is concrete or a permutation (`g(1, n - 1)` or `g(y, x, n - 1)` inside `g<T, U>`) | `E10305`, although the instance set is finite: the inferred rule cannot tell such a binding from one that grows. The explicit forms are accepted. | Write the type arguments: `g<i32>(1, n - 1)`, `g<U, T>(y, x, n - 1)`. |
| A generic value nested close to the 96-level instance limit (`W^95<String>` built by inference and passed to a generic function) | Compiling it takes about 6 s of CPU on a debug build: the ownership checks grow faster than the depth. | Keep generic values well below the instance limit; name an intermediate struct. |
| A generic chain more than about 95 levels deep that branches at every level behind `raw` or `Box` pointers (`S_k<T> { a: raw S_{k-1}<A<T>>; b: raw S_{k-1}<B<T>>; }`), with a boxed `volatile` overlay at its bottom | Before its `E10305`, the `Box` rule's search visits 4,096 instances whose type arguments are about 95 levels deep: about 8 s and 300 MB on a debug build, once per type. | Do not branch a generic chain at every level; name the instances you need. |

## 24. Data inclusion (`embed`) is staged

Chapter 13 of the specification describes `embed`, but the compiler does not
implement it yet (issue #158).

| Position | Effect | Guidance |
|---|---|---|
| A constant context: a module-level `const` initializer, an array extent, a `case` label, or an enum member value, including `len(embed(...))` | `E90006` ("'embed' is not yet supported"), once per site. An `embed` inside a form that is not constant anyway (an array or struct literal, a call, a lambda), or next to another part of the same expression that is not constant and is folded first (`f() + len(embed(...))`), reports only that part's `E10224`, and a constant that depends on the staged one reports `E10224` where it is used. | Load the asset at run time, for example with `std.amiga.dos` or `std.iff`, or write the bytes as an array literal in a module-level or local `let` |
| Anywhere else, including a local `const` and a module-level `let` | `E10213` ("'embed' is only allowed in a constant context"), although the specification's examples use these positions for the finished feature | The same as above |
