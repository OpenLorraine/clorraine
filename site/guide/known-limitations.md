---
title: Known limitations
description: "The accepted limitations of Clorraine v1.4, summarised for users and linked to the authoritative list."
---

# Known limitations

Clorraine is a developer preview. This page summarises the limitations that
matter when you evaluate or use it. The authoritative list, including compiler
edge cases and their workarounds, is
[docs/known-limitations.md](https://github.com/OpenLorraine/clorraine/blob/main/docs/known-limitations.md).

## Project-wide

| Limitation | Impact | Guidance |
|---|---|---|
| Developer preview | Interfaces, the installer, and platform support may change | Use it for experiments and feedback, not production work |
| Linux x86_64 and Windows 11 x64 only | v1.5.0 installs on Linux x86_64 and Windows 11 x64; WSL2 and Remote-WSL are not claimed | macOS is on the way |
| Host floor | glibc 2.38+; Ubuntu 24.04 is the minimum baseline | Ubuntu 22.04 cannot run the rc24 host tools |
| Toolchain and emulator | rc24 only; FS-UAE 3.2.0+; a licensed Kickstart 3.1 A1200 ROM for `hosted-amiga` runs and a licensed Kickstart 1.3 ROM (`--kickstart13`) for `hosted-amiga-13` A500 runs | KS3.0 is untested; the emulated A500 has 512 KB of slow RAM besides its 512 KB of chip RAM; AROS is manual-only and not an acceptance path |
| Emulator runs end after 90 seconds | `clorraine run --emulator` stops a program that has not finished, Amiga boot included | Programs that run forever, such as the showcase demos, play [in the browser](/examples/) |
| No Workbench in the emulator run | The FS-UAE run boots straight into your program, without a Workbench screen | Programs that open windows on Workbench need a Workbench setup of your own |
| VS Code extension on the Visual Studio Marketplace only | VSCodium and other Open VSX editors cannot install it; an Open VSX listing is not planned | Use VS Code (Microsoft's build); the installers install the [extension](https://marketplace.visualstudio.com/items?itemName=openlorraine.clorraine) from the Marketplace, and rerunning one moves a v1.2.0 install onto automatic updates |
| Windows: host floor | Windows 11 x64; Windows 10 and PowerShell 7 are untested; ARM64 is refused | Use Windows 11 x64 with Windows PowerShell 5.1 |
| Windows: execution policy | Scripts do not run by default; Group Policy takes precedence over the bypass | Run the installer with the one-time `-ExecutionPolicy Bypass` |
| Windows: administrator step | Installing rc24 asks for UAC approval once | Approve it, or pass `-Toolchain` with an existing rc24 |
| Windows: toolchain folder | The rc24 compiler cannot run from a path with a space, such as `C:\Program Files` | The installer uses `C:\ProgramData\Clorraine`; pass `-Toolchain` only with a root without spaces |
| Windows: Clang debug builds | Clang rejects the emitted C under `-Werror` (#151) | Use GCC (w64devkit or MSYS2 UCRT64) or set `CLORRAINE_CC` |
| Windows: SSH logons | The rc24 compiler does not start from an SSH logon | Run the CLI in the signed-in desktop session |
| Windows: path shapes | UNC workspaces, paths over 260 characters, and a comma in the `%TMP%` path are unsupported | Use a local folder with a short path |
| Windows: unsigned binaries | SmartScreen or Defender may ask before the first run | Compare the downloads with the release `SHA256SUMS` first |
| Host-only CI | The GitHub Actions runner does not execute the Amiga legs | Run `make verify` locally for full acceptance |
| Amiga gates need licensed media | Advanced Workbench gates cannot run on a bare machine | Supply your own media; no ROM or Workbench image is distributed |

## Platform profiles

| Profile | Limitation |
|---|---|
| `hosted-amiga` | Targets AmigaOS 2.0+ through libnix `-mcrt=nix20` |
| `hosted-amiga-13` | A500 baseline: 68000, OCS, 512 KB chip, Kickstart 1.3; the 2.0+ modules are rejected with `E11200` |
| `freestanding` | Provisional ABI for LorraineOS; no heap, so `String` and `Box<T>` are unavailable |
| `host` | For development and tests; it is not an Amiga artifact |

## Amiga surface

- **RTG is Picasso96 on UAEGFX and the emulated Picasso IV.** CyberGraphX,
  CGX4, PIP/video overlay, CLUT palette editing, hardware sprites on RTG, and
  RTG text/font rendering are out of scope.
- **Exec worker tasks have no DOS process context.** A task created by
  `std.amiga.exec.createTask` may use arithmetic, module-level scalars, and
  `reportTaskResult`; it must not call DOS, Intuition, `std.io`, allocate, drop an
  owning value, or block. Use a message port and a DOS process for that work.
- **Some optional services are narrower than their APIs.** Clipboard writes
  accept only one IFF `FORM` (not `CAT` or `LIST`); `clipboardWriteText` and
  `clipboardReadText` handle text clips.
  The clipboard opens its unit for each read or write, and a read can still
  hold off later writes while another program keeps the unit open, or when
  another program left a clip that declares more data than it holds. Each operation may load the clipboard
  device from `DEVS:` again, which can show a volume requester on a floppy-only
  system; the behaviour is proven on the Workbench 2.04 and 3.1 devices, and
  3.1.4 and later are untested. Serial, parallel, and printer prove typed
  open/close; datatypes proves parsing and a drawn picture;
  network proves a TCP echo through `tcpEcho`. `drawDTObject` blits the
  laid-out, remapped picture because the 3.1 class's `DTM_DRAW` draws nothing;
  a drawn picture keeps its window open until it is disposed, and a custom
  screen that closes first, or a failed layout, releases it (open it again). Nonvolatile stores pad with
  zeros; vbcc builds do not guard against the 3.1 library's `DeleteNV`
  changing register D2. The full list is in the authoritative document.
- **Screen captures hold the drawing queued before the call.** The layer
  calls all wait for the blitter. A source check proves the waits; the
  Kickstart 1.3 gate confirms them but cannot catch every race.
- **Menu labels are proven on Kickstart 1.3 custom screens.** Workbench and
  2.0+ screens use the same pens but no gate captures a menu there.
- **Sizable Workbench windows need Kickstart 2.04 (V37).** `EVENT_REFRESH` asks for a
  redraw of the whole window, and the GadTools event calls never deliver it;
  the refresh and the `SizeWindow` resize are proven on Kickstart 3.1 only.
  Their FS-UAE gate stalls in about one run in six, with a plain C probe as
  well, so it retries once (#242).
- **Device I/O that needs chip memory goes through chip memory.**
  `deviceDoIO` copies a buffer outside chip memory through a chip copy below
  Kickstart 2.0 and for `trackdisk.device`'s raw commands on every version (the
  2.0+ raw path is source-tested only); a
  Zorro II DMA driver that needs 24-bit memory needs a suitable buffer from the
  caller, and a command whose device keeps the data pointer after the request
  is outside the safe surface.
- **Interrupt handlers never claim an interrupt.** The servers behind
  `addHandler` and `addPortHandler` always let later servers run, so a ports
  handler runs on every level-2 interrupt no higher server claims and must be
  short.
- **Screen text is clipped by the runtime.** `drawText` on a screen clips at
  the screen edge itself. A color font that does not fit draws nothing, and so
  does text whose visible part is far wider than the screen or that cannot get
  its small chip-memory raster. Clipping is proven on Kickstart 1.3 with the ROM
  topaz font; kerned and right-to-left disk fonts follow the same rule but have
  no target run. `fill` and `draw` are not clipped to the screen (#264).
- **The NDK is not redistributed.** The SDK image builds from public upstream
  sources and verifies downloaded inputs.

## Compiler edge cases

The compiler has a small set of accepted-source edge cases outside the
robustness closeout. They are pre-existing, are not regressions, and do not
appear in the validation corpus. Most are tracked together in issue #150.
Examples include:

- Two modules that declare enums of the same name share one C declaration, so
  a member can read the other module's value (issue #148). Give enums unique
  names across the program.

- An imported enum or handle type used as a cast is rejected with `E10309`.
- A non-integer explicit enum member is accepted without a type check.
- A runtime integer converted to a handle can fail the strict host build.
- Some volatile-array copies and prefix-row shapes can emit `memcpy` into
  volatile storage and fail the strict build.
- A module `const` that does not fold in a `case` label is rejected by the C
  compiler.
- A `cstring` made from a temporary and passed to an API that keeps the
  pointer, such as an `openScreen` title or a `createPublicPort` name, lives
  only until the function that opened the screen or port returns. Keep the
  text in a named `String` that outlives the screen or port (issue #149).
- An `Array<str>` of views reads freed memory if it outlives the `String`
  behind a view: a view of a named local pushed into an array the function
  returns is accepted (issue #338). A view of a temporary pushed into an array
  that leaves the function, or inside a loop, leaks its text instead (issue
  #119). Store owned `Array<String>` values when the array outlives the
  function.
- Compile time doubles with each nested loop, so about 20 nested loops stall
  the compiler and the language server (issue #156). A long run of statements
  that each wrap the previous binding's inferred type grows compile time and
  output size faster than the source (issue #159). Each `defer` block that
  returns doubles the function's C and multiplies its compile time (issue #386);
  keep one per scope.
- The compiler stops with an internal error when one C function nests deeper
  than 65,536 levels. No program within the parser's own limits is known to
  reach it.
- A local or zero literal of a chain of a few thousand nested structs is
  slow for GCC to build and fails the strict build (issue #355); the chain's
  definitions alone build in close to linear time.
- Releasing a very deep `Box` list or `Array` tree uses C stack in proportion
  to its depth; raise the Amiga task stack for long ones.
- A module-level `const` that measures a generic instance emits C that does
  not build (issue #178); measure it in an extent or a function body.
- `S {}` for a struct whose first field is a nested array or struct fails the
  strict C build (issue #179); `T {}` with an enum `T` emits an undeclared
  type (issue #181).
- A 2 GiB module array with a fill initializer does not finish compiling
  (issue #180).
- In the SDK image, `vc +aos68k …` can report `No config file!` at random;
  name the configuration instead: `vc +/opt/amiga/bin/aos68k …`
  (issue #103).
- A row slice used only inside a function-pointer field is declared after
  the struct, so the C does not build (issue #198).
- A local inferred from a member read on a type-parameter value
  (`let d = c.v;`) is emitted as `i32` at every instance: a float member is
  silently truncated and a struct member fails the C build. Reads `d.v` are
  checked per instance; uses of `d` itself are not. Read `c.v` directly
  (issue #199).
- A valid dot call on a member path of a type-parameter value
  (`c.v.f()`) is not judged per instance: a callable field, a generic
  function, or a receiver of the wrong type emits C that may not build; a
  missing member or a non-callable field is reported (issue #203).
- By design, at a float instance a literal beside a type-parameter value
  takes the instance type, so `x < 1` and `x + 1` with `x: T` are accepted
  where the concrete `f < 1` reports `E10200`; write `1.0` (issue #225).
- Generic `unsafe { return x + n; }` at a `raw` instance reports a false
  `E10200`, and `let r = x + y;` or `(x + n) == z` there emits C that does
  not build; write
  the pointer arithmetic in a concrete function or use a literal offset
  (issue #236).
- A generic `x + y` over two operand types that unify (`u16` and `u8`) is
  emitted in the right operand's type, so the sum is narrowed and a literal
  beside it is judged against that type; convert the operands to one type
  first (issue #245).
- `c.v + 4` with `c: U` is typed `i32` at every instance: a `u32` member
  fails the strict C build and `let r: u8 = c.v + 4` reports a false
  `E10200`; a float member is reported (issue #217).
- A function name as a dot-call receiver (`dbl.ap(3)`) emits C that does
  not build; call `ap(dbl, 3)` (issue #218).
- A qualified function used as a value (`let f = Mode.low.high;`) can fail
  the C build when its module path is also an enum member (`Mode.low`).
  Call it directly or use a local forwarding function as the value.
- A dot call on an enum member with a function of that name
  (`Color.green.name()` with `func name(c: Color)`) is rejected in every
  spelling; call `name(Color.green)` (issues #244, #259).
- At a generic instance, `c.assert(1)` or `c.v.assert(m)` whose receiver
  has a callable `assert` field reports `E10218`, and `c.m.panic()` with a
  text member or `c.v[1].assert(m)` reports `E10212`, and `x.panic()` at an
  instance with a `panic` field or a raw pointer reports `E10200`; call the
  field in a concrete helper or use the free form (issue #269).
- A dot call to a generic function on a local inferred from an imported
  enum member (`q.id()`), such an array local passed whole to a generic
  parameter, or an array literal of members passed with an explicit type
  argument emits C that does not build; call `id(q)` or declare the local's
  type and pass the local (issue #295).
- In a generic body, a write through a raw value known only at the instance
  (`h.ptr.f = 4` with `h: T`) reports `E10024`; write `(*h.ptr).f = 4`
  (issue #293).
- A view of a compiler-generated owner or temporary stored through a raw
  pointer (`*pv = stringOf("t")`), also inside a stored struct or array
  literal, reports `E10030`, even when every read
  happens while the owner is still alive (in the same `unsafe` block, or
  before the function returns). A call argument's or template's owner stored
  through a local raw pointer that names storage outside the function is
  still accepted and dangles after the function returns (also through a
  `const` raw local), and a named local, a call
  result, or a conditional of owning struct literals holding such a view is
  not traced. Store a view of a named `String`
  instead (issue #283).
- A template stored through a raw pointer that is not a frame local of the
  storing function (`put(p: raw str)` storing `*p = $"t{n}"`, a global raw
  pointer, or a call-result pointer) leaks its text; build it in a named
  `String` first (issue #289).
- A generic nested element loop instantiated at a type whose element is not
  an array (`T = String[2]`) stops with an internal compiler error instead of
  `E10043` (issue #308).
- A by-value element loop over owned elements in a generic function
  (`for (x in xs)` with `xs: T[3]` at `T = String`) releases each element
  twice; write `for (borrow x in xs)` (issue #309).
- A generic function whose simple name another, earlier module also
  declares can emit a call to an undefined instance; use a unique name
  (issue #310).
- A call that lends a place and moves the same place into a `take`
  parameter in a later argument (`lenS(x, sinkS(x, k++))`) is accepted;
  the lend reads an empty value, or freed memory in a generic body. Make
  the `take` call a statement of its own (issue #307).
- `readFile` and `writeBytes` with a view of 2 GiB or more transfer nothing:
  `readFile` returns `0`, as at end of file; read in smaller chunks
  (issue #272).
- A `freestanding` m68k debug build with float arithmetic does not link;
  build with `--release` (issue #273).
- A volatile intrinsic dot call in a module-level initializer
  (`let V: u8 = unsafe R8.readVolatile8();`) reports `E10212`; write
  `readVolatile8(R8)`. On a generic receiver whose instance has a callable
  field of that name, the field is not called (`E10200`).
- An enum member written with its module or through an import alias as a
  `case` label (`case lib.Color.blue:`) reports `E10224`; import the enum
  under its own name and write `case Color.blue:` (issue #150).
- A `panic` message that reads a field known only at a generic instance
  can emit C that does not build, including through a raw sum or an inferred
  local. Read the field in a concrete helper or pass a typed message parameter.
- A condition on a generic call over a member read (`if (id(c.v))` with a
  float member) is accepted and tests the value for truth; compare
  explicitly (issue #203).
- On the Amiga profiles a failed `seekFile` now leaves the file readable;
  a vbcc build shows it under `vamos`, but no FS-UAE gate proves it on a
  target (issue #256).
- On an m68k GCC build, `seekFile` on a file opened for reading returns
  `true` for a position the file does not have, negative or past its end
  (issue #277).
- vbcc builds: `-O2` folds `z / z` to `1`, so `0.0 / 0.0` prints `1`
  (issue #278), and `readFile` at the end of a file writes `255` into the
  buffer's first byte (issue #279).
- A function named like a standard-library `ffi` call (`func Write(...)` beside
  `std.io`) captures the library's own call, and the C build fails; rename it
  (issue #238).
- An `ffi` binding to a name the target's headers define as a macro of
  either kind, or its C compiler reserves, reports `E11101`: on the Amiga
  profiles the exec, graphics, and intuition calls (`AvailMem`, `Wait`) and
  constants (`MEMF_ANY`), on host `EOF` and `NULL`, on `hosted-amiga` vbcc's
  libc macros (`memcpy`, `strlen`, `abs`, …) and keywords (`__reg`), and a C
  or GCC keyword (`inline`, `_Alignof`, `__func__`) everywhere; call them
  through a standard-library module or a runtime helper. A name only the
  runtime appended after the program defines is rejected too, although it
  would build, and a newer GCC can reserve a word the list lacks.
- An `ffi` binding to a C library function the headers already declare, with
  other C types (`func strlen(s: cstring): usize;`), emits a conflicting
  prototype and the C build fails; on `freestanding` the same holds for the
  runtime's own `memcpy`, `memset`, `memmove`, `memcmp`, and `strlen`
  (issue #243).
- An `ffi` function named like a header typedef or a typedef of the vbcc
  headers is not checked on the vbcc build of `hosted-amiga`; the GCC legs
  reject it with `E11101`.
- `let g = abs;` with an `ffi` function `abs` emits a wrong local type;
  annotate it as `func(i32): i32` (issue #253).
- `x == x` and signed/unsigned `==` emit C that fails a strict `-Werror`
  build (issue #221).
- `$"{r}"` with `r = c.v << 1` (`c: C`) emits an undeclared
  `cl_text_unknown`; `c.v + 2` works (issue #223).
- Several C lines written for one source line share one `#line`, so a C
  diagnostic can name a later source line (issue #351), and a function's
  implicit `return` maps to its closing brace (issue #344).
- A value cannot be read or written through a dereferenced `Box`
  (`unsafe *b`); the C does not build. Use `boxWith` and `boxSet` from
  `std.mem` (issue #114).
- A string literal loses some bytes: `\xE9` and other bytes that are not
  UTF-8 become U+FFFD, and the text ends at a `\0` (issue #347); a C
  trigraph such as `"a??=b"` fails the strict C build (issue #346).
- A user function named like a runtime helper can receive the compiler's own
  call: a `cl_assert_fail()` without parameters silently disables `assert`.
  Do not start a function name with `cl_` (issue #348).
- A function imported as `main` can be taken for the program's entry point
  (issue #349), and `1e400` is accepted although it does not fit an `f64`
  (issue #350); the C does not build.
- A struct literal through an import alias (`import { N as M }`, then
  `M { … }`) names an undeclared C type (issue #352).
- A fixed array of structs in the parameter of a function-pointer field
  (`f: func(B[2]): u8;`), or behind a `raw T` field where `T` is such an
  array, can fail the C build; pass a slice or a pointer to one struct
  (issue #353).
- A lambda called in a module-level initializer reads a later binding of its
  own module as zero; declare that binding first (issue #377).
- A view of a temporary is accepted and reads freed memory when it leaves
  through an expression lambda, some conditionals, an element of an array of
  views, a call through a function value, a generic parameter, `slice`, a box, or
  a second local in a loop; use an owned `String` (issue #370). An owned temporary behind `&&` in a loop
  condition (issue #371), and an array of owned values lent straight from one
  call to the next (issue #372), leak.
- `volatile` on a pointer (`list: volatile raw u8`) does not protect the pointer
  itself, so writes to such a register can be dropped (issue #405). Declare the
  register `volatile usize` and cast.
- In a generic body, a growable array whose element is a fixed array of more than
  64 owned values crashes when it is released (issue #401). Put the fixed array
  in a struct.
- In a generic body an argument can be evaluated although `&&` or a conditional
  skips its call (issue #391).
- In `unsafe` code, these free or read wrong memory: `*p = f(borrow *p)` (issue
  #392), a literal arm that moves parts of the destination through a pointer
  (issue #393), and `*(&x)` of an array parameter (issue #396). `return *p;` of a
  fixed array returns zeros (issue #394), and `a = *p` of the array itself loses
  it (issue #395).
- A `[borrow s]` capture of a moved local is accepted and reads an empty value
  (issue #373).
- These are accepted but fail the C build: modules named `a.b` and `a_b` in
  one program (issue #362), a callable field of a binding whose name a module
  shares when that module exports a value of the field's name (issue #368),
  a function imported under the name of an `Array` method (issue #369), a
  growable array of owned values stored into an element chosen at run time
  (issue #398), and a generic call as a statement whose result is a fixed array
  (issue #400).
- A store to a field of a slice element whose index has a side effect
  (`ds[next()].n = 4;`) stops the compiler; put the index in a local first
  (issue #381).
- A module that an initializer reaches only through the type of a value, without
  writing one of its names, is not initialized first (issue #379).
- A returned struct that can hold a view, from a call that gets a temporary for
  a view parameter, is rejected with `E10030` even when the called function does
  not keep the view.
- A dot call can be judged with the parameter mode of an unrelated function of
  the same name in another module (issue #376).
- A local or global within a few hundred bytes of the 2 GiB limit is
  accepted but fails the m68k C build (issue #172); a type over the limit
  reports `E11202` where it is written or built by a literal.

Each case has a workaround in the
[authoritative limitations document](https://github.com/OpenLorraine/clorraine/blob/main/docs/known-limitations.md).
If you hit one, a minimal reproduction in an issue is valuable.

## Nesting limits

| Limit | Guidance |
|---|---|
| Source nesting is limited to 1,024 levels and written types to 64 levels; deeper input reports `E20009` once per file | Bind parts to `let` locals, move code into helper functions, or use `switch` for a long `else if` chain |
| The compiler reserves 512 MiB of address space for its thread; an address-space limit below it stops the binary with "cannot start the compiler thread". Type nesting and inline drop depth are bounded, so a 100,000-struct chain compiles on 8 MiB of stack | Raise `ulimit -v`, or allow overcommit |
| Tens of thousands of module-level `const` or `let` bindings are slow to compile (about 75 s for 30,000 on a debug build; issue #200), a long chain of enum members that read another enum's members still folds recursively, and long chains through `sizeof` or enum members compile slowly (issue #193) | Keep module-level bindings to a few thousand |
| Generic instances are limited to type arguments 96 levels deep and 1,024 type nodes, and to 4,096 instances per program; past these, `E10305` | Do not wrap a type parameter on each recursive call |
| `sizeof` of a generic instance whose layout counts more than 4,096 instances along its paths (a branching generic chain 9 levels deep) reports `E10224` | Measure a smaller instance or a named non-generic struct |
| An inferred self-call with a concrete or permuted type argument reports `E10305` | Write the type arguments explicitly |
| A generic chain about 100 levels deep that branches at every level behind pointers, with a boxed overlay, takes about 8 s to reject | Do not branch a generic chain at every level |
| A generic value nested close to the 96-level instance limit takes about 6 s to compile | Keep generic values well below the limit |
| vbcc rejects emitted C nested deeper than 128 blocks, and clang's default bracket depth is 256 (issue #50) | Use m68k GCC or host GCC for deeply nested programs |

## v1.1 ownership surfaces

| Surface | Limitation |
|---|---|
| `Box<T>` allocation | Allocation failure traps; `Box<T>` is not nullable. Use `Box<T>?` as an optional slot |
| `Box<T>` moves | A boxed value cannot be moved out of its box; use `boxSet` or `boxWith` |
| `Box<T>` FFI | A direct box crossing is `E10105`; use `boxWith` or a C-facing struct |
| Capturing closures | Ephemeral and inline-only; they cannot be stored, returned, or captured again |
| `take` captures | Rejected in v1 |

## Staged language features

| Feature | Limitation |
|---|---|
| Data inclusion (`embed`) | Specified but not implemented (issue #158): `embed` reports `E90006` in a constant context and `E10213` elsewhere. Load the asset at run time |

## Verification limits

- AddressSanitizer child programs in the SDK image may need a non-PIE link.
  `make asan` handles this automatically.
- Benchmark instruction counts are guest CPU instructions, not cycle counts.
  They are useful for deterministic comparisons, not for claiming hardware
  performance.
- ASan does not instrument the m68k-only optional C shim; that code is covered
  by static review, host record models, and m68k runtime gates.
- The Kickstart 1.3 build compiles against NDK 3.2 headers, so it checks that
  the code compiles, not that it uses only 1.3 names; a source check rejects
  an unguarded use of a listed 2.0+ name in the shared runtime's functions,
  and the A500 gates run it.

## Reporting a limitation

If a limitation is not listed, open an issue with a minimal source file, the
command, the profile, and the compiler version. The project treats a failing
specification test as an implementation bug, never as a reason to weaken the
test.
