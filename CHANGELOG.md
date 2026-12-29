# Changelog

## [Unreleased]

### Changed

- A fixed array of numbers, or of other values that copy, is copied when a
  function gets it, as chapters 3 and 6 say (#123). What the function writes to
  its parameter, in any mode, stays in the function, and the parameter keeps the
  values of the call when something else changes the caller's array.
  **Breaking:** a function that filled its caller's array through `borrow a:
  u8[4]` fills its own copy now. Take a slice instead: `func fill(borrow a:
  u8[])`, called as `fill(borrow slice(a, 0, 4))`. `W10001` marks a call of a
  function that declares such a parameter `borrow`. A function that changes its
  parameter and lets a view of it out, in its result, in a container that it was
  lent or through a lambda, is `E10030`. In such a function, and
  in one that passes the address of the parameter to an `ffi` function, the
  address is that of the copy, which ends with the call. The copy is made only in
  a function that changes the parameter, or that writes other memory and names
  the parameter; `W10004` counts it. A wrapper that fills an array for its caller
  through an `ffi` function, a file read or a register block has to take a slice
  as well. An array of owners (`String[4]`) is lent as before.
- Two modules that declare a type of one name are rejected with `E11101`, also
  when one is an enum or a handle. Two structs or two handles were already; two
  enums, or types of two kinds, were accepted, and a member could read the other
  module's value (#148). **Breaking:** rename one of them. A program that
  declares a type that a library module has which it loads, directly or through
  another module (`struct File` beside `std.io`), has to rename its own.
- The C backend builds a typed tree of the C it writes, and one printer turns
  the tree into text. Names, casts, literals and `#line` rules each have one
  place. The backend is a crate that depends on the new crate `clc-ir`
  only: it gets the lowered program with every type, call target and release
  already decided, and has no type table to ask (#45).
- A name in a call reaches, in this order, what its own module declares, what an
  import binds, the only function of that name elsewhere in the program, and the
  only `ffi` function. A module's own `ffi` function came last before, so a
  user function, a generic function or a function value named `Write` or `abs`
  could take a library's call, in the worst case without a message (#238).
- A dot call reaches the function its type check found: an operation of the
  growable array, or a function the module of the receiver's type exports. A
  function value of the same name in an unrelated module could take the call
  without a message; an unrelated function or an import of that name got the
  program rejected or failed the C build (#369, #376).
- A dot call on another module's binding (`lib.count.twice()`) reaches the
  function of that module. A function of the caller with that name took the call
  without a message. A parameter or a local with the name of a module shadows it
  there too, so a call that only the module could answer reports `E10212` now.
- Every declaration of a type follows the types it needs. Slices of slices, row
  slices that only a function field names, and arrays of a later struct in a
  parameter list build now (#125, #198); types that need each other complete
  still do not (#353).
- A statement that shares a source line with a closing brace is attributed to
  that line again (#344), and the branch of an `else if` has its own line.
- C nested deeper than 65,536 levels stops the compiler with an internal error
  that names the function, and no C file is written.
- The IR and C backend no longer carry deferred `Materialize` value fills,
  `Closure`/`ClosureCall`/`Text`/`TemplateBuild` value carriers, or the backend
  guard traversal: conditional, short-circuit and store-target checks lower to
  explicit planned statements and branch blocks before C emission, and
  templates, text conversions, closure values/calls and generic panic messages
  lower to ordinary calls with concrete plan facts. Loop conditions likewise
  keep their checks and effects in explicit statements, so the compiler no
  longer needs the GCC 15 loop-condition sequence-point split workaround
  (#345).
- Evaluation order, runtime checks and owned-value placement now follow source
  order in the IR for the G3 issue batch (#128, #130, #132, #133, #134):
  effectful operands are sequenced into statements in source order, lazy paths
  keep their checks, and runtime bounds/division/float checks are standalone
  planned checks with source-line directives.
- The IR ownership plan is the move authority for owned stores, raw aliases,
  conditional arms and module initializers (#337, #46); the C backend reads
  planned move facts instead of value-shape heuristics.

### Fixed

Programs that ran with a wrong value or freed memory twice:

- A null `static str?` field in a struct literal shifted the fields after it in
  release builds (#380).
- `c.m`, a call through an import alias, and a qualified or aliased enum member
  read a local of the same name that was not in scope (#358, #363, #364).
- `sizeof` of a fixed array of row pointers measured one pointer (#356).
- A field read straight from a struct literal, in a conditional arm or in a
  generic body, released the literal's values twice (#390).
- In a generic body, the release of a growable array whose element is a large
  fixed array read the buffer with the wrong element type and crashed (#401).
- An array stored through a condition whose arm builds it in place
  (`a = c ? [x, y] : a;` with owned elements) released the old elements twice
  (#389).
- `volatile` on a pointer (`list: volatile raw u8`) qualified what the pointer
  points at, so a C compiler could drop a store to the register (#405).
- A module that an initializer names only in a qualified call is initialized
  first (#365), also when a lambda in the initializer names it (#367). Two
  modules that name each other in this way are a cycle, `E11100`.
- In a generic body, an argument that is a conditional was evaluated although
  `&&`, `||` or a conditional skipped its call, and its value leaked (#391).
- A statement that is a conditional of struct literals ran the calls of a field
  that is a conditional itself although the other arm was chosen, or did not run
  them at all (#312).
- `len` of a conditional of fixed arrays in the condition of a loop ran both
  arms.
- A loop in a `defer` block never ended when it stood in another loop or in an
  `if`, and its condition made a value.
- The fields of a struct literal, the elements of an array literal and the parts
  of `slice` run in source order wherever the expression stands. A field with a
  literal, a choice or a part of a call's result in it could run after a later
  one (#331, #341, #420), and so could the operands of a loop condition.
- An operand keeps what it read when a later one changes it: the condition of a
  choice (`f(flag ? a : b, turn())`), an element that a view in an array literal
  names (`[a[k], a[++k]]`), and an array in a literal. A `volatile` value that
  fills an array is read once.
- What a call in the condition of a loop makes is released in every round;
  `lend(mk(k).names[0])` before a later operand leaked it.
- Reading an element of a chosen array, `(c ? a : b)[i]`, or taking a `slice` of
  one emptied the array, or the program was rejected because it used the array
  later. Both lend the array now, as a field read does (#434).
- An array literal with a field of a chosen variable, `[(c ? p : q).s]`, freed
  the field twice (#429). The part moves out of the variable.
  **Breaking:** what moves out of a chosen variable follows the rules for the
  variable itself, in a literal, a field and a store. A later use of the part is
  `E10020`, a part of a lent parameter is `E10034`, and a part of a part is
  `E10026`. Some of these programs ran; others read an emptied value.
- A row that a condition chose for an array literal, `[c ? rows[0] : rows[1]]`,
  left an emptied row behind. **Breaking:** it is `E10026`, as `[rows[0]]` was:
  an element or a row does not move out of an array because a condition chooses
  it. So is an element of a chosen new array, `(c ? mk(1) : mk(2))[i]`, as
  `mk(1)[i]` was (#435). Move a whole array, or `clone` the element.
- A function that lent its read-only parameter for writing, `func f(a: P) {
  change(borrow a); }`, could leave the caller with a freed field.
  **Breaking:** it is `E10024`, as writing to the parameter was (#438). It covers
  what a callee can change: a struct, an array, and a slot that may become
  `null`; `xs.push(v)` on a read-only `Array` lost the element for the caller.
  Declare the parameter `borrow`. A handle, a copied value and `xs.get(i)` stay
  accepted.
- The length of an array literal is known, but the calls and updates in its
  operators did not run: `len([a() + b(), k++])` called nothing and left `k` alone.
- Lending a choice between a field and `null` (`show(c ? null : o.s)`) took the
  value out of the field.
- A view chosen from two new values whose calls take a value
  (`let v: str = c ? view(same(mk(1))) : view(same(take s));`) released the taken
  value twice.
- A chosen variable, or a part of it, that is lent for writing
  (`change(borrow (c ? p : q))`) is lent like the variable itself.
  **Breaking:** a view of either variable that is read afterwards is `E10032`; it
  read freed memory. A module variable as an arm is `E10038`, and a writable
  `slice` of a chosen read-only parameter is `E10041`; both were accepted and
  wrote to the variable.
- An element loop over an array field of a literal that a condition chooses made
  the literal once for every element (#427).

- `*p = f(borrow *p)` released a field that `f` had replaced a second time, also
  when `f` reached it through a pointer that a module-level variable holds
  (#392).
- A literal that takes parts of its destination through a pointer,
  `h = H { x: p.x, y: mk() };` with `p = &h`, read them after they were freed
  (#393). `a = *p;` with `p = &a` lost the value (#395).
- `p.s = f(v.s);` with `p = &v`, and `v.s = f();` where `f` reads `v` through a
  pointer that it gets in a struct or that a module-level variable holds, gave
  `f` an empty text: the old value was released first. The same in a lambda that
  captured the array, `a[i] = f(a[1]);`, and in an element loop.
- `a[0] = f(borrow slice(a, 0, 2));` released an element that `f` had replaced a
  second time, in safe code; so did `p[0] = f(p);`, `p.s = f(p);` and a store
  through a pointer in a struct.
- A store through a pointer reached the wrong object when its value changed the
  pointer: `gp.s = f();` where `f` moves `gp` on. The target is read first now.
- `p.s = v.s;` with `p = &v` lost the text.
- `f((*p).s, p)` with a `take` parameter released the text that `f` had stored
  in its place; so did `p.f((*p).s)`, `f((*p).s, borrow *p)` and `xs.push(*p)`
  with `p` at an element of `xs`.
- An array literal that reads the array it replaces through a slice, a pointer or
  a view (`a = [5, w[0]];` with `w = slice(a, 0, 2)`) read the elements that it
  had just stored, or freed text.
- `for (borrow e in r) { e = [9, r[1][0]]; }` read the 9 that it had just stored,
  and `r[1][0] = c ? f(r[1][0]) : g();` worked on a copy of the row, which freed
  text twice.
- `gp.a[f()]`, read or stored, went through the pointer that `f` left in `gp`. The
  base is read before the index now.
- `f(borrow a, change(…))` and `f(a, a[0]++)` with a `take` parameter saw the
  array after the later argument had changed it; in an arm of `?:` and on the
  right of `&&` and `||` every parameter did. An `ffi` function that fills an
  array (`fill(borrow a, i++)`) got a copy.
- A new value that a condition chose for a call whose result views it
  (`o = keeps(on ? stringOf("b") : l);`) was released too early.
- In a generic function, a choice of arrays of owners before an argument with an
  effect (`show<T>(on ? a : b, next())` at `String`) emptied the chosen array.
- A view that a function returned or stored of its array parameter named a
  temporary of the caller when a later argument had an effect
  (`return head(a, next());`), and was read after the caller had returned.
- `i8(-128) / i32(-1)` stopped the program, although the quotient fits: the
  check looked at the type of the dividend, not at that of the operation (#342).
- On the host, `sizeof` and `offsetof` were counted in 64 bits, wider than a
  `usize`: `(sizeof(i32) - a) >> 1` with `a: usize` of 7 kept the bits above 32.
- `"\xE9"` and other bytes that are not UTF-8 became U+FFFD, and a text ended at
  its first `\0` (#347).
- A function of the program named `cl_assert_fail`, or like another function of
  the runtime, took the compiler's own calls: `assert` could do nothing (#348).
- A module-level initializer that calls a lambda read a later binding of its
  module as zero; the binding is initialized first now (#377). **Breaking:** one
  that reads itself in this way, which read zero, is `E11100`.
- `return *p;` of a fixed array returned zeros (#394), and `*(&x)` of an array
  parameter read past it (#396).
- `[borrow s]` of a local that has moved was accepted and read an empty value; it
  is `E10020` (#373). One of a local that was never set is `E10021`.

Programs that were accepted and failed the C build:

- A signed division whose dividend was cast from a narrower type
  (`i32(small) / n` with `small: u8`) or an enum, and one of a masked, shifted or
  chosen value (#111); a divisor that the C compiler folds to zero
  (`a / (b - b)`), which traps at run time now (#382).
- A copy of a `volatile` array into a variable, a field, an argument's temporary
  or a result; the compiler copies it element by element (#150).
- A conditional with an array literal as an arm, passed to a call that `&&`,
  `||` or a conditional may skip, an array literal or such a conditional passed
  to `slice`, and an array field of a chosen struct in an array literal.
- Conditionals of two nulls on the Amiga profiles (#332); nulls passed to a
  lambda with captures, and generic functions that only a module initializer
  calls, by their full name (#375); literals with a field
  left out whose zero needs inner braces, up to a limit (#179); `T {}` in a
  generic body (#181); generic structs that only a constant names (#178);
  strings with `??` (#346).
- The address of a fixed-array parameter as a pointer to the array, in a generic
  body and in a `[borrow a]` capture (#318).
- A pointer that only a store of a field into itself reads (`p.xs = p.xs;`,
  #317), or a literal used as a statement.
- Modules whose paths differ only in `.` and `_` (#362); a program with a
  function named like a compiler helper of hooks or boxes, or one imported as
  `main` (#349); `ffi` declarations that name a type with `_` or `Q` (#406) or
  an enum through an import alias (#409).
- Discarded generic calls that return a fixed array (#400); arrays of
  pointers to rows (#354); a callable field of a binding named like its module
  (#361); generic library functions called through an import alias (#360); a
  `String` passed to a `str` parameter of a closure that captures (#357).

Programs that get a clear answer now:

- Two modules that bind one C function with types that differ in C are `E11101`
  (#407),
  and a generic `main` is `E11104` (#410). Both failed the C build.
- A view of a temporary that leaves its statement through a local, a struct or
  a call is `E10030`; it read freed memory. The check does not look into a called
  function, so a returned struct that could hold the view is rejected as well.
- A loop over the rows of an array that stores a view of a value made in the
  round, `row = [mk().v];`, is `E10030`, as `row = mk().v;` was; it leaked each
  value (#424).
- A `defer` block that stores a view of a value made in the block into a variable
  outside it, alone or in a struct, is `E10030`; it read freed memory, also when a
  later `defer` read the variable (#121). So is a
  struct that keeps a view of a value which ends with its statement.
  **Breaking:** the store itself is refused, also when nothing reads the view.
- The compiler no longer panics when a loop stores a view next to one that it
  read from an earlier round.
- A variable or a struct that keeps a view of a new value keeps the value too,
  also when the view reads a part of it, what a call that takes its argument
  returns, or a choice: `let v: str = view(c ? mk().name : other());`,
  `let v: str = view(same(take s));`, `let h: Holder = keep(view(mk().name));`.
  Some were `E10030`, others read freed memory. A view of an element of a new
  array stays `E10030`, also where a condition or a call hid it.
- A block or a `switch` case that stores a view of a value one of the arms makes
  (`if (g) { v = c ? view(mk()) : "none"; }`) is accepted; the value lives as
  long as `v`. It was `E10030`, as it still is in a loop.
- A field that is left of a partly moved variable can be read through a choice:
  `(c ? p : q).n` after `p.s` moved was `E10025`.
- A private function is no longer reached by its full path when a type has the
  path's first name (#378).
- A `defer` that reads a local is accepted when another local has its name
  (#366).

Other fixes:

- A template placeholder inside a loop condition now keeps its bounds and
  division checks, so an out-of-range index or zero divisor reports E11211 or
  E11210 instead of being skipped.
- A fresh owning aggregate whose field is projected through a nested chain
  (`mk1(i).a.s`) releases the owning fields the projection does not select,
  including when the projection is a loop condition (#117).
- A fresh owning struct read on the right side of a short-circuit condition
  is released once on the evaluating path (#115).
- A template bound to a local view (`let v: str = $"t {n}";`) or stored
  through a frame-local raw view pointer (`unsafe { *pv = $"t{n}"; }`) now
  releases its backing at the owning scope or function return instead of
  leaking it (#313, #289). A template stored through a raw pointer that is not
  rooted in a frame local remains a documented leak.
- A value-position struct literal read through a field
  (`P { a: counter, b: next() }.a`) is stored before the field is read, so
  the strict vbcc build accepts it as the host and m68k GCC builds do (#113).
- A module-level initializer that passes a value to a `take` parameter no
  longer leaks temporaries that the consumed value only borrows. Nested call
  arguments, a field or field chain of a fresh struct, conditional arms and
  conditions, a field of a conditional of fresh calls, and a fresh struct's
  field moved into a taken literal or array element are each released once,
  matching a function body. The consumed value itself is still released by
  the callee (#110).
- Assigning an owned struct conditional to a binding whose chosen literal
  arm moves a field of that same binding, directly
  (`p = ok ? Pair { a: p.b, b: … } : …;`, `f = ok ? FA { xs: f.xs, … } : …;`)
  or through a conditional field (`a: c ? p.a : …`), keeps the moved value
  in the new value and releases only the old value's other contents, once.
  The old value was released whole after the move, so the binding held
  freed storage (a use-after-free). The same holds in a loop and for nested
  literals and arms, and when the field moves out through a conditional of
  the binding itself (`a: (c ? p : mkP()).a`, `a: (c ? p : q).a`, nested
  conditionals, a fixed-array field, and in a generic body). A debug build
  no longer stops at these assignments with an internal verifier error
  (#324).
- An assignment whose right side lends the destination writably keeps the
  callee's write and releases the old value once: a `borrow` argument
  (`p = ok ? Pair { a: bump(p), b: … } : …;`, `p = ok ? rebuild(p) : …;`,
  and the whole-call form `p = rebuild(p);`, also as a method call), the
  destination's address passed in the right side (`rawBump(&p)`), or a
  lambda that captures it with `[borrow p]`. The same holds for a field or
  element destination (`bx.p = rebuild(bx.p);`, `xs[i] = rebuild(xs[0]);`),
  for a call through a func-typed local, parameter or module-level global
  (`let fv: func(borrow Pair): Pair = rebuild; p = fv(p);`, also a global
  `gf` declared in this or an imported module), and for a
  fixed-array destination whose array-literal or call arm lends it
  (`xs = ok ? [mkP(), Pair { a: bump(xs[0]), … }] : …;`,
  `v = ok ? redo(v) : …;`, also a fixed-array field or element). An arm
  that moves a field of the destination into a literal it passes to a call
  (`a: look(Pair { a: p.b, … })`, `a: first([p.b, …])`) keeps the moved
  value too. The old value was saved before the right side ran and released
  after the store, so the field the callee replaced or the arm moved was
  released twice (a double free) (#325).
- A module-level initializer that passes a struct conditional to a call,
  where a struct-literal arm has an owned field that is itself a
  conditional (`let n: i32 = cntP(ok ? P { a: c ? note("d") : note("o") } :
  P { a: note("h") });`), moves the chosen value into the literal and
  releases it once, as the same expression in a function body does. The
  initializer copied the chosen value and released both copies (a double
  free). The same holds for nested conditionals and for arms that are
  nested literals, calls or a field of a fresh struct
  (`c ? mkP("m").a : …`) (#329).
- A module-level initializer literal stored field by field whose owned field
  reads a field of a conditional of fresh calls
  (`let n: i32 = cntK(K { n: 1 + 1, p: (c ? mkQ() : mkQ()).p });`) moves
  that field out of the chosen call result instead of copying it, so it is
  released once. It was released with the literal and again with the call
  result (a double free). The same holds for nested conditionals, field
  chains, nested literals and a literal in a conditional's arm (#329).
- A store whose right side reads a projection through a raw pointer
  (`p.s = clone(r.s)`, `w.xs = p.xs`, `w.xs = (*p).xs`) into storage whose
  address the function takes keeps the old value until the store and
  compares the addresses before emptying the source, so a self-move no
  longer loses or leaks the value (part of #129).
- An owned initializer of a three-clause `for` loop is released once when
  the loop exits, on a false condition with zero trips, after a `break`,
  and in a flat loop, instead of leaking on some of those paths (#305).
- A `defer` written directly in a `switch` clause runs when the clause
  completes normally, before it falls through or leaves the switch, and its
  deferred `return` decides the result (#304).
- An early `return`, `break` or `continue` runs only the `defer` blocks its
  path registered: a `defer` written after the exit, or in a sibling
  branch, no longer runs, and the enclosing scope's cleanup still runs once
  after the inner one (#303).
- Reassigning a struct whose only owned storage is a fixed-array field
  (`struct H { xs: String[1]; }`, `v = mk();`) releases the old elements
  before the store instead of leaking them, also for nested aggregates and
  when the right side reads the old value (#183).
- An owned `String` passed to a `take` parameter of type `str` is no longer
  leaked. The callee receives only a view, so the caller now keeps the
  `String` and releases it at the end of its scope instead of clearing it
  after the call. This covers direct, dot, and indirect calls, guarded
  operands, module initializers, and generic `take v: T` parameters at
  `T = str`; at `T = String` the value still moves into the callee (#291).
- In a generic body, a lent argument of type `T` is no longer released
  twice at `T = String` when a later argument must run first, such as a
  fresh `String` result or `k++` (`both<T>(first, stringOf("t"))`). The
  value the compiler keeps to preserve evaluation order now only reads the
  caller's value, including in a loop body and a loop condition. The same
  holds for a lent conditional (`run ? a : b`), also with a fresh call as one
  arm, which is released once on its own path (#306).
- `textWidth` is exact for text wider than 32,767 pixels: the runtime
  measures in chunks that graphics' 16-bit `TextLength` cannot wrap and
  sums them (saturating at the `i32` maximum), and no longer stops at
  32,767 characters. Proven on Kickstart 1.3 with topaz 8 and diamond 12
  (#263).
- The volatile intrinsics can be called as dot calls, as spec 04 §11
  states: `unsafe p.readVolatile8()` is `unsafe readVolatile8(p)` and
  `p.writeVolatile16(v)` is `writeVolatile16(p, v)`, with the same checks
  (`E10604` outside `unsafe`, the address converts to `raw uN`, the value
  to `uN`) and the same emitted C inside function bodies, for locals,
  fields, call results, module constants (`Hw.REG.readVolatile16()`), and
  type-parameter receivers at each instance. A callable field of the same
  name on a concrete receiver is still called. The dot form accepts only the
  written argument count the grammar gives (`E10308`). In a module-level
  initializer the dot form is still rejected (`E10212`); write the free
  form there (#261).
- A store judges an `unsafe` prefix on part of its target as the read of
  the same spelling does: the prefix covers only its operand (spec 04 §7),
  so `(unsafe p).f = 4` reports the member step through `p` (`E10600`) and
  `(unsafe h.ptr)[0] = 5` the raw index (`E10602`), while
  `(unsafe *p).f = 4` and `unsafe p.f = 4` stay accepted. An index
  expression above the prefix is outside it too. An update such as
  `(unsafe p.q).f++`, whose raw step is inside the prefix, is now accepted
  as its read is. A store through a raw element (`ps[0].f = 7` with
  `ps: raw S[2]`) now needs `unsafe`, as its read does; it was accepted
  outside `unsafe`. **Breaking:** stores and compound stores whose raw step
  sits outside an inner prefix, or that step through a raw element outside
  `unsafe`, are now rejected; wrap the whole target or use an `unsafe`
  block (#294).
- A write whose path crosses a raw pointer writes the pointee, so the
  checker no longer reports it as a write to the binding: `h.ptr.f = 4`
  through a raw field of a read-only parameter, `q.f = 4` through a `const`
  raw local, and `p.f = 4` through a copy-captured raw pointer are accepted
  inside `unsafe`; a write to the pointer itself keeps `E10024`, `E10023`,
  or `E10402`. In a generic body whose raw step is only known at the
  instance the old report remains (#293) (#290).
- `(unsafe null).panic()` and `(unsafe null).assert(m)` report what
  `panic(unsafe null)` and `assert(unsafe null, m)` report.
- An `unsafe` prefix on a raw store covers the whole target, including a
  dereference inside its pointer expression: `unsafe *hp.ptr = 11;` is
  accepted as its block form is (#292).
- A raw-pointer sum used as a condition in a generic body reports only
  `E10218` at the instance, as its concrete twin does; it also reported
  `E10602` (#286).
- An `ffi` function named like a typedef, an object, or an enumerator the
  profile's C headers declare (`size_t`, `FILE`) reports `E11101` instead of
  emitting a prototype that does not build (#260).
- An `ffi` binding to a GCC built-in function the headers do not declare,
  with a type other than GCC's (`func sqrt(x: i32): i32;`), reports
  `E11101`; a binding with GCC's own type (`func sqrt(x: f64): f64;`) keeps
  building (#266).
- `null.panic()` reports `E10012`, as `panic(null)` does (#269).
- An imported enum member, and a local inferred from one, is judged as the
  module-local member: a generic call (`f(Color.red)`) uses the
  enum's instance, an array of members is an array of the enum (also as a
  `for` loop's elements), and stores,
  member reads, dot calls, `assert`/`panic` receivers, and conditions with a
  `null` arm report what the module-local twin reports (#258).
  **Breaking:** programs the twin rejects are now rejected too, including
  ones that built: `q = 1.5` into a local inferred from a member (`E10200`),
  `g(1, Color.red)` and `g(x, Color.blue)` with `x: i32` through one
  generic parameter (`E10200`), `f<u8>(Color.red)`, `arr[0] = 1.5` and
  `let x: u8 = arr[0]` with `arr` a listed array of members (`E10200`), and
  `(Color.red).assert(m)` or `q.assert(m)` (`E10218`). A generic dot call on
  a local inferred from a member (`q.id()`), and such an array local passed
  whole to a generic parameter, still emit an unknown instance (#295).
- `x.panic()` with `x: T` and `c.v.assert(m)` on a member of a type-parameter
  value are their free forms `panic(x)` and `assert(c.v, m)`, judged at each
  instance; `c.v.assert(m)` whose member has a callable `assert` field
  reports `E10218` at that instance instead of emitting C that does not
  build (#269).
- A generic `switch` whose scrutinee is a call, a dot call, a conditional,
  a negation, an operation over operations, an indexed member read in an
  operation, or a local inferred from a member read reports `E10222` at the
  first instance where its type is not an integer, an enum, or `bool`; it
  emitted C that did not build, or switched on a truncated value (#247).
  **Breaking:** a scrutinee that built only by truncating a float
  (`switch (id(c.v) + 1)` at a float member) is now rejected.

## [1.5.0] - 2026-12-11

### Added

- The site has a Credits and thanks page: the projects and people Clorraine
  builds on, ships, or downloads, and how it uses each (#39).
- `std.amiga.intuition`: `openWorkbenchWindowSizable` opens a Workbench
  window with a native sizing gadget; it delivers `EVENT_REFRESH` when part
  of it was exposed and the window must be redrawn, and `EVENT_RESIZE` when
  its size changes (spec appendix §8) (#99).
- `clorraine setup --kickstart13 PATH`, `--kickstart13`, and
  `CLORRAINE_KICKSTART13` select a Kickstart 1.3 ROM for A500 emulator runs;
  the VS Code extension's `clorraine.kickstart13.path` passes it (#100).
- `std.amiga.clipboard`: `clipboardWriteText` writes text as one IFF `FTXT`
  clip with a `CHRS` chunk, and `clipboardReadText` reads the first `CHRS`
  chunk's bytes back (spec appendix §14.18) (#146).

### Changed

- `openDisplay` shows the whole view at the system's normal display
  position. It used the ViewPort offsets 0x81, 0x2c, which counted that
  position twice and pushed the display right and down past the visible
  area. **Visible:** a program's display moves up and left;
  `openDisplayAt(front, back, 0x81, 0x2c)` keeps the old placement (#92).
- ASL save mode (`newFileRequester(…, true)`) works from Kickstart 2.04;
  it asked for asl.library V38 (#93).
- Ctrl-C ends `audioStop`, the serial, parallel, and printer reads and
  writes, and `delayTicks` (after its current slice of at most 10 ticks)
  with `***Break`; the requesters, `showAlert`, and the clipboard stay
  unbreakable, and a socket call returns -1 on Ctrl-C, as documented
  (#92).
- The spec gives the Kickstart minimum of the Workbench, icon, and
  expansion modules and of
  `std.amiga.utility`, `gadtools`, `asl`, `regions`, and `commodities` as
  2.04 (V37), the version they open; the ASL save mode works on that
  minimum, and the `Box` rows write the parameter mode first
  (`take value: T`), as the grammar does (#93).
- `clorraine run --emulator -p hosted-amiga-13` boots an Amiga 500 (68000,
  OCS, PAL) with your Kickstart 1.3 ROM instead of the Amiga 1200; the guest
  wrapper links the 1.3 runtime. `-p hosted-amiga` keeps the A1200 with
  Kickstart 3.1 (#100). **Breaking:** for `-p hosted-amiga-13`, `--kickstart`
  is now a usage error, and `CLORRAINE_KICKSTART` and the remembered
  `kickstart=` no longer apply; remember the 1.3 ROM once with
  `clorraine setup --toolchain PATH --kickstart13 PATH`.
- Amiga programs carry a much smaller runtime: the fault line is written
  without `printf`, the shim's DOS calls are inline library calls, and
  message ports no longer come from amiga.lib, so a program links only the
  pieces it uses. A release `hello` for `hosted-amiga` drops from 23,680 to
  6,676 bytes of `.text`, and the scored benchmarks from 42% to 72% (#85,
  #86).
- Integer formatting on the 68000 divides in 16 bits below 65,536, so the
  `strings` benchmark runs 18.5% fewer instructions (#87).

These programs were accepted and are now rejected, because their emitted C
did not build, computed a wrong value, or silently dropped code, or because a
language rule was not applied. An entry marked **Breaking** names programs
whose C built and ran before.

- Free and resolved-dot `assert` and `panic` validate their argument counts
  and message types. `assert(cond)` and `cond.assert()` still work. Untyped
  `null`, unsupported message types and unnarrowed eligible nullable messages
  report `E10012`, `E10200` and `E10010` respectively, including at generic
  instances where the message type is only then known (#262, #270).
  **Breaking:** an `assert` message that is not text (`assert(ok, 3)`), an
  extra argument (`assert(ok, "a", "b")`), `null` (`assert(ok, null)`,
  `panic(null)`), or an unnarrowed nullable message built before; the
  message was evaluated but not printed. Pass a text message or leave it
  out.
- Recorded generic arithmetic used as a condition is checked at the concrete
  instance, including in `assert`, `&&` and `||` (#280). **Breaking:** a
  numeric sum used as a condition (`if (c.v + c.w)` with `c: T`) built
  before and tested the sum's C truthiness; compare explicitly
  (`(c.v + c.w) != 0`).
- The right-hand side of a store through a raw dereference is read with an
  ordinary store's checks. A moved, uninitialized, or unnarrowed nullable
  value, an unsafe operation outside `unsafe` (also after an
  `unsafe`-prefixed target such as `unsafe (*p).f = *q;`), or a view whose
  owner was moved reports `E10020`, `E10021`, `E10010`, `E10600`–`E10604`,
  or `E10022`. The moved, uninitialized, nullable, and dangling-view stores
  read freed memory, a null pointer, or an uninitialized value (#271). A
  local read only by such a store no longer reports a false `W10000`.
  **Breaking:** a dereference, address-of, pointer arithmetic, pointer cast,
  or volatile access to the right of an `unsafe`-prefixed target
  (`unsafe (*p).f = *q;`) built before; the prefix covers only the target,
  so write `unsafe (*p).f = unsafe *q;` or use an `unsafe { }` block.
- A view stored through a raw pointer (`*pv = v`, `pv[i] = v`,
  `q.names[0] = v`, `h.ptr[0] = v`), also as a field or element of a stored
  struct or array literal (`p[0] = Holder { names: [view(..), "u"] }`),
  reports `E10030 borrow of a
  compiler-generated owner does not live long enough` when a
  compiler-generated owner or temporary that is released before the target
  can be read backs it (#283). Through a pointer held by a local of the
  function, a backing the function keeps until it returns (a call argument,
  as in `*pv = view(stringOf("x"))`, outside any loop or `defer` block) is
  still accepted; through a parameter, a capture, a global, or a call
  result, no generated backing is. A named local or a call result that holds
  such a view is not traced (see the known limitations). Most of these
  stores left a dangling view. **Breaking:** some rejected stores built and ran before, for
  example a read of the stored view inside the same `unsafe` block
  (`unsafe { *pv = stringOf("t"); println(v); }`), a store whose view is
  never read or is replaced before any read, a call argument's view stored
  on every pass of a loop through the same pointer, and a call argument's
  view stored through a parameter, capture, global, or call result and read
  only before the function returns
  (`unsafe { *p = view(stringOf("x")); println(*p); }`). Keep the value in
  a named `String` that outlives every read of the stored view.
- Paths continued past an enum member report `E10212` at the first bad
  part, including in an array extent or enum initializer. Paths that use
  the built-in `Box` type as a value or receiver report `E10219`
  (#265, #282).
- A struct, enum, or handle name used as a value, bare, imported, or
  module-qualified (`let y = W;`, `lib.W.v`, `W.len()`), reports `E10219`
  once, naming the type path as written (#215). `Color.len()` keeps its
  `E10200`, and a constant context keeps its `E10224`.
- Beside a float, a negated hex or binary literal (`f == -0xFFFFFFFF`) is
  judged by its value, as its decimal twin: outside the `i32` range it
  reports `E10202` (#219).
- Two `case` labels of one `switch` with the same value after folding
  report the new `E10229 duplicate case value {value}` (#167), and a second
  `default` reports the new `E10230 duplicate default label` (#228). The
  rule is in spec 05 §10 (STMT-18) and spec 14.
- An extent's `sizeof` operand measures what it names: a non-constant inner
  extent (`sizeof(u8[G])` with a module `let G`) reports `E10224`, and a
  type-parameter measure (`sizeof(T)` in a generic struct field) reports
  `E10224` even when a module struct shares the parameter's name, instead
  of measuring that struct (#176).
- On `freestanding`, a `text(…)` call that reaches the formatter through
  an `ffi` block named `text` reports `E11200 'text' is not available on
  profile 'freestanding'`, as importing `std.fmt` does; its C did not link
  (#138).
- A type larger than 2^31 − 1 bytes reports `E11202` where a literal builds
  it (`let b = [a, a];`, `W2<Mid> {}`), and once per site where a generic
  function writes or builds it at an instance, naming the instance type
  (#172).
- Each instance of a generic body is judged as its concrete twin for an
  ordering between a member read and an `i32`-range integer literal at a
  float member (`c.v < 1`, #225), for pointer arithmetic outside `unsafe`
  (`E10602`, #226), and for a compound assignment's store back into its
  target (`z += n` at an `i8` instance, `E10200`, #227).
- A `case` label is judged as an initializer of the scrutinee's type, as
  `let x: T = label;` is: `case ~0:` and `case 200 + 100:` on a `u8`, or a
  `u8` constant on an `i8`, report `E10200`, and a label that does not fit
  reports `E10202` (#233, #234). In a generic body each instance judges its
  labels: `case 257:` at a `u8` instance reports `E10202` (#229).
  **Breaking:** labels that built before but are not valid initializers of the scrutinee's type
  are now rejected too, exactly as the `let` is: a typed constant of another
  type whose value happens to fit (`case K:` with `K: u8 = 100` on an `i8`),
  `case 1:` on an enum or a `bool` (also at such a generic instance),
  `case Color.green:` on an `i32` with the module's own `Color`, and
  `case sizeof(i32):` on a `u8`. A module-qualified label
  (`case lib.Color.blue:`) still reports `E10224` (#258).
- A generic ordering, arithmetic, or `-`/`~` whose operand is a mixed
  generic operation (`(x + y) < z`, `(x + y) / z`, `~(x + y)`) is judged by
  the type the instance computes for it, and reports `E10200` or `E10222`
  as its concrete twin, including pointer arithmetic at a `raw` instance
  (#224).
- At a float instance, a doubly negated hex or binary literal beside a
  type-parameter value (`x == - -0xFFFFFFFF`) reports `E10202` at the inner
  negation (#231), and a negated hex or binary literal beside a generic
  float member read (`c.v < -0xFFFFFFFF`) reports `E10202` at the literal
  instead of `E10200` at the read (#237), as its decimal generic twin
  (`c.v < -4294967295`) does.
- An imported or module-qualified enum name (`Color.len()` after
  `import { Color } from lib;`, `lib.Color.len()`, `m.Color.blue`) reports
  what the module-local name reports: `E10200` for `len()` and `E10212` for
  a member the enum does not have (#230).
- A compound assignment by `null` (`p += null` on a `raw` pointer inside
  `unsafe`, `b += null` on a `Box<i32>?`) reports `E10012 'null' is not
  allowed here` at the value, as `p = p + null` does; it was accepted and
  emitted `p + NULL` or a silent `p + 0`.
- `let b = Box;` after `import { Box } from std.mem;` reports `E10219 'Box'
  is a type, not a value`, as the unimported name does (#232).
- An `ffi` binding to a name the compiling profile's C headers define as a
  function-like macro (`func AvailMem(requirements: u32): u32;` on
  `hosted-amiga`, where `proto/exec.h` defines it inline) reports
  `E11101 duplicate declaration of 'AvailMem' in module '…'` with a help
  that names the macro; its prototype did not build (#240). The names are
  the new committed list `compiler/src/codegen/c_macros.txt`; a name listed
  only for the Amiga profiles stays bindable on `host`. **Breaking:** on
  `hosted-amiga` the list also holds the C library functions vbcc's headers
  define as macros (`memcpy`, `strlen`, `labs`, …), so binding one of those
  is rejected there, including some that built with m68k GCC.
- A member of an imported or module-qualified enum (`Color.blue` after
  `import { Color } from lib;`), and a local inferred from one
  (`let q = Color.green;`), is judged with its enum type as the
  module-local member is: a conversion or `case` label reports `E10200`
  (`let f: f64 = Color.blue;`), an operator `E10222` (`Color.blue + 1`,
  `-q`, `q < Color.red`), a condition `E10218` (`if (Color.blue)`), and
  `text(q)` or `$"{q}"` `E10500` (#258). The template and `text` forms did
  not build. **Breaking:** the conversions, labels, operators, and conditions
  built before (the member was emitted as its integer value) and are now
  rejected, as their module-local twins are. A generic call with such a
  member (`f(Color.red)`) and an array literal of members are not judged yet.
- A dot call on an imported or module-qualified enum member
  (`Color.green.name()`) reports the module-local twin's `E10212` and
  `E10309`; its C did not build (#244). The false rejection all spellings
  share is #259.
- A `switch` scrutinee must be an integer, an enum, or `bool`: a float,
  `str`, struct, array, `raw`, or view scrutinee reports `E10222 operator
  'switch' is not defined for '{type}'` once, at the scrutinee, and its
  labels are not judged against it. A generic scrutinee that is a type
  parameter, a member read on one (also indexed), or an operation over them
  reports at its first offending instance; a few other generic shapes are
  not judged yet (#247).
- `let b = std.mem.Box;` reports `E10219 'Box' is a type, not a value`, as
  the bare and imported spellings do; its C did not build (#248).
- A compound assignment to a null-shaped target (`let z = null; z += null;`,
  `z += 1`) reports `E10012` at the target, as `z = z + null` does; the
  first did not build (#250).
- Every index of a store target is read before the right-hand side, at any
  depth and through member steps and raw dereferences, as spec 04 §3 orders
  them (#127, #267). A local used only in an outer index (`grid[d][1] = 3`,
  `rows[a].v = 9`, `(*p).rows[d].w[0] = 5`) no longer reports a false
  `W10000`, and an uninitialized or moved one reports `E10021` or `E10020`.
  A right-hand side that moves a local an index reads (`t[s.len() - 1] = s`)
  and an update whose index moves one (`grid[0][eat(take s)]++`) are
  accepted; they reported a false `E10020`. **Breaking:** a store whose
  index reads an uninitialized or moved local, whose right-hand side reads
  a local its index moved (`row[eat(take s)] = i32(s.len())`, which read
  the moved string), or whose index calls a function that can clear a
  global's null narrowing the right-hand side relies on (`E10010`), built
  before and is now rejected; a store through a raw dereference applies
  the same checks (#271).
- At a float member, `c.v == - -0xFFFFFFFF` with `c: U` reports `E10202` at
  the inner negation, as its concrete twin does (#246). **Breaking:** it
  built before and compared the `i32`-wrapped value.
- An `ffi` binding to a name the compiling profile's headers define as an
  object-like macro (`func EOF(): u32;` on host, `MEMF_ANY` on the Amiga
  profiles), or a word its C compilers reserve (`inline`, `_Alignof`,
  `__func__` everywhere; `__reg` on `hosted-amiga`), reports `E11101` with a
  help naming the macro or the keyword; its prototype did not build (#252).
  An object-like macro that only renames a declared function (`popen` on
  MinGW-w64) stays bindable. **Breaking:** on `hosted-amiga` the list holds
  every macro of the whole unit, so a name only the 2.0+ runtime's headers
  define (they follow the program) is rejected although it built.

### Diagnostics

Programs that were already rejected now report each cause once.

- A dot call whose receiver path starts with a value that has no such
  member (`lib.Color.len()` with a function `lib`, or a struct `lib` without
  a `Color` field) reports `E10212` once instead of twice (#249).

- `%`, `&`, `|`, `^`, `<<`, and `>>` report one `E10222` for an operand they
  do not take and give their result no type, as `+ - * /` do, so nothing
  that uses the result reports again (#222).
- `len(Color)` and a value use of a module's own `Box` struct report
  `E10219` naming the type, instead of a type-specific message (#215).

### Fixed

- Inside `unsafe`, a field or element store through a raw parameter's own
  pointer (`p.f = 4`, `p.f += 3`, `p[1] = 4`, also with a `const` parameter)
  writes the pointee; it reported `E10024` (#284). A write to the parameter
  itself (`p = q`) keeps `E10024`.
- An `unsafe` prefix covers a bare dereference target: `unsafe *p = 6;`,
  `unsafe *p += 1;`, and `(unsafe *p) = 6;` build and run as their
  `unsafe { }` block forms do; they reported `E10600` (#288). The right-hand
  side keeps its own `unsafe` judgment.
- On `host`, text a program printed before a `panic` or runtime fault
  reaches standard output when it is a pipe or a file; the runtime flushed
  only standard error before aborting (#287).
- `setDma` in `std.amiga.custom` switches copper DMA. Its register overlay
  sat at `$DFF000` (`BLTDDAT`) and read-modify-wrote it without the
  set/clear bit, so `DMACON` never changed. It now writes `DMACON`
  (`$DFF096`) once per call, `$8080` to enable and `$0080` to disable,
  without reading the write-only register or touching the other DMA bits;
  an emulated A500/KS1.3 (FS-UAE) gate reads the change back from `DMACONR`. The spec's
  overlay examples, the stdlib appendix's register-base declaration, and
  the MMIO guide's example now use the same layout (#281).
- The screen `fill` and `draw` documentation, in `std.amiga.graphics` and
  spec appendix-stdlib §9, no longer says `graphics.library` clips them.
  A screen's RastPort has no layer, so the caller keeps the coordinates
  inside the screen's bitmap; the window calls stay clipped by their
  layer. The calls themselves are unchanged (#264).
- The SDK registry records a Kickstart 2.04 (V37) minimum. `2.04` is a
  valid `min_os`, the generated coverage lists each capability's minimum,
  and Bundle 8 and the ten capabilities that call V37 libraries (the
  Workbench, icon, and expansion rows, the sizable Workbench window,
  regions, GadTools, ASL, hooks, and the commodity broker) now say 2.04
  instead of 2.0. The public coverage page shows Bundle 8 as 2.04, 5 of 5,
  and the total as 82 of 82; it listed 4 and 81. The `hosted-amiga`
  profile still builds for 2.0 (#275).
- `bufferNew` and `bufferFrom` return `null` for a size the heap cannot
  hold, on every hosted profile, instead of trapping; a size of 0 still
  gives an empty buffer (#105).
- `audioPlay` plays at the sample's own period and volume; on the A1200 it
  played no tone until `audioControl` set them (#107).
- A failed `seekFile` or `fileLength` on the Amiga profiles leaves the file
  at its position and readable; it left the file in error, so every later
  `readFile` returned `-1`. An earlier read or write error still stays.
  Shown under `vamos` for vbcc builds; not proven on a target (#256).
- A commodity broker is activated once it is built, so it receives its
  events (#92).
- Amiga shim fixes (#92): a failed `layerBeginUpdate` is ended without
  claiming a complete redraw; the screen, window, and layer fills accept
  their corners in either order; text draws and widths bound their count
  to 32767; the AppIcon's V44 position tag is passed only on V44+; an
  AppWindow keeps its window open until it is removed (a safety net; remove
  the AppWindow first, as the spec requires); an initial ASL path
  like `DH0:foo` splits into `DH0:` and `foo`, and the accepted path joins
  as `AddPart` does (it returned `CNEXT:asl.txt/asl.txt`); a replied,
  dropped, or deleted ARexx command reports RC 0; the requested serial baud
  rate is applied; the generic device handle refuses `narrator.device`; and
  the native display turns raster DMA off at free only when it turned it
  on.
- Templates and `text()` print a non-finite float as `nan`, `inf`, or `-inf`
  on every profile that formats, as spec 04 now states; glibc printed
  `-nan` for `0.0/0.0` and libnix `NaN` (#93).
- On host and the Amiga profiles, `Write` returns `-1` for a negative length
  (a view of 2 GiB or more) instead of writing past the view, and `0` for an
  empty one without touching its buffer; the runtime's copy helpers accept
  an empty range with a null pointer. The freestanding unit defines `memmove`, which GCC
  may call, and defines `_start` only for m68k, x86-64 Linux, and AArch64
  Linux; any other host's C runtime supplies the entry (#92).
- A dereference in an index of a prefix-`unsafe` store target
  (`unsafe row[*q] = 6`, `unsafe grid[*q][0] = 3`) is accepted, since the
  prefix covers the whole target; the innermost index reported a false
  `E10600`.
- `x.assert(m)` and `m.panic()` (with a string `m`), also on a module
  binding (`lib.ok.assert(m)`), are `assert(x, m)` and `panic(m)` when no
  field or function of that name applies, and emit the free forms' C; they
  reported `E10212` or `E10219` (#126). `c.panic()` with `c: cstring`,
  named, returned by a call, module-qualified, or read through a narrowed
  raw pointer, is `panic(c)` too; an explicit `cstring?` needs narrowing,
  as in the free form (#269). A few generic receivers are not resolved
  yet. A callable struct field named
  `assert` or `panic`, called as a statement, now calls the field: an
  `assert` field was never called (the statement asserted its first
  argument), and a `panic` field's C did not build.
- `readFile` returns `-1` on a read error that moved no bytes, so a caller
  can tell an error from the end of the file (`0`) on `host` and the Amiga
  profiles (#66). A read that moves some bytes and then fails returns the
  count; the next call returns `-1`. Callers that stop on `<= 0` keep working.
  The contract is in `std.io` and spec appendix §4.1.
- A compound pointer step inside `unsafe` (`unsafe { p += 1; }` on a
  `raw` pointer) is accepted and emitted as `p = p + 1`, as the spec's
  `p += n` means; outside `unsafe` it still reports `E10602` (#235).
- Menu item labels are drawn in the screen's detail pen, so they show on
  custom screens and on Workbench instead of matching the menu box (#142).
- `deviceDoIO` and `deviceSetBuffer` use chip memory for
  `trackdisk.device`'s raw reads and writes on every Kickstart, not only
  below 2.0 (#145).
- A runtime fault or panic inside an interrupt handler no longer crashes the
  machine: the handler stops being called and the main task reports the
  fault line with exit code 20 at its next wait (#95).
- `drawDTObject` draws the picture: it lays the object out for the window's
  screen and blits the remapped bitmap, because the 3.1 picture class's
  `DTM_DRAW` drew nothing into the window (spec appendix §14.8). A drawn
  picture keeps its window open until it is disposed, and a custom screen
  that closes first releases it, so no pen is released on a closed screen
  (#153).
- Ctrl+C during `clorraine run --emulator` stops FS-UAE and removes the
  private `clorraine-emulator-*` run folder, on Windows and Linux, as a run
  that ends normally does (#152).
- `clorraine build --release` and `--size` on Linux probe the host C
  compiler's linker once and use the plain `-O2`/`-Os` line (no section
  collection, no strip) when it rejects `--gc-sections`, instead of failing
  the link (#154).
- A generic struct field whose extent is a `const` (`struct V<T> { a: T[K]; }`)
  is a fixed array, not a view, so its instances build (#177).
- Constant chains through `sizeof`, `offsetof`, enum members, and `len` fold
  in dependency order on bounded compiler stack, except chains of enum
  members that name other enums' members (#193, the stack part).

### Verification

- `make gate` selects the leg that runs each runner script: `asan` for
  `asan-suite.sh`, `ubsan` for `ubsan-suite.sh`, `run-fault-amiga` for its
  script, and `verify` for the scripts only `make verify` runs
  (`drop-helpers.sh`, `bench-shape.sh`). Before, a runner script selected
  only `check`, which never ran it (#257).
- `make gate` selects one FS-UAE gate's own `sdk-*` target for a change to
  its script, and every gate that uses a fixture for a change to that
  fixture (through its recipe, its script, or a make prerequisite); the
  helpers every gate shares select `verify` (#241). Before, a gate script
  or fixture selected only `check`.
- Every vbcc invocation in the gate harnesses and the SDK scripts names the image's
  configuration (`+/opt/amiga/bin/aos68k`), so `vc` reads it every time,
  and the `No config file!` retries are gone (#103); 400 compiles in a row
  had no failure. A hand-typed `vc +aos68k` is in the known limitations.
- `examples/amiga/gui.clo` passes its string literals directly instead of
  building a `String` only to convert it (#194).
- The differential fuzzer generates six more program families, each checked
  against an output computed independently of the compiler: call argument
  order, `defer` order (with an owned value's release checked under
  AddressSanitizer), generic instances, module initialization
  order, names that collide with C keywords and C library functions, and
  lambdas (#47). The first runs found #238.
- The A500 fault-cleanup gate compares the Shell's current-directory lock, not
  only its name, and starts every case in `SYS:S` (#47).
- The Kickstart 1.3 build is held to the 1.3 boundary by a source check of the
  shared runtime's 2.0+ names (#144).

## [1.4.1] - 2026-12-04

### Changed

These programs were accepted by v1.4.0 and are now rejected, because their
emitted C did not build or computed a wrong value.

- A literal next to an operand whose type is a type parameter takes that
  type (#163, #209): `x + 3` with `x: T` computes at each instance's own
  width. A float instance no longer truncates (`x + 3` at `f64` gives
  `4.5`, not `4`), and a `u8` instance wraps at 8 bits. A literal that does
  not fit an integer instance reports `E10202`, and one compared with a
  `bool` instance reports `E10200`.
- A hex or binary literal wider than 32 bits with no context type reports
  `E10202`, as a decimal one does (#155). A cast no longer hides a literal
  whose magnitude needs more than 32 bits (#211): `u32(5000000000)` and
  `i32(-5000000000)` report `E10202`, and a float cast reports a negated
  literal below the `i32` minimum, which the emitted C would wrap. A float
  cast of a positive literal keeps its value (`f64(5000000000)`).
- `==` and `!=` between a `bool` and an integer report `E10200` (#166),
  and so do generic comparisons whose instance makes that pairing (#208,
  #210), including member reads on a type-parameter value (`c.v == b`).
- A type parameter used as a value (`let y = T;`, `T.v`) reports `E10219`
  (#207), and a cast to a type parameter (`T(7)`) reports `E10201` (#164).
  A module enum keeps its meaning in a dotted path (`Color.green` inside
  `func f<Color>`).
- An overlay value can no longer be bound by a local `const` or passed by
  value to a generic parameter, direct or dot call, bare or wrapped (`T`,
  `G<T>`) (#186, #197); it reports `E10207`.
- Arithmetic, bitwise, and shift operators on a type-parameter value or a
  member read on one are checked per instance (#204): an instance without
  the operator reports `E10222` at the operand, once per site.
- A member path on a type-parameter value is checked per instance (#189):
  a member the instance does not have reports `E10212`.

### Fixed

- Types: `Box<G<T>>?` is the optional box (#185); a parameter type ending in
  `>>` can be followed by another parameter (#169); `let a: G<i32>= …` and
  `let b: G<G<i32>>= …` parse (#195); a type argument after `name <` no
  longer counts one extra level toward the 64-level limit (#160).
- C emission: the zero literal of a struct with an enum field (#187), a
  slice type used only inside a function-pointer type (#188), the Box drop
  helper next to a user `ffi` function named `box` (#191), and a generic
  struct literal that holds itself through `Array<Box<…>>` inside a generic
  function (#192) build under the strict flags.
- Compile time: the zero helper of a deeply nested struct chain clears the
  struct with one call (#190), and module constants fold in dependency order
  with a shared result table, so a long `const` chain no longer grows the
  stack or takes quadratic time (#193). Deep chains still have limits; see
  the known limitations.
- Diagnostics: an annotated overlay literal reports `E10207` once (#196).
- Amiga: `layerMove`, `layerSize`, `newLayer`, and `freeLayer` wait for the
  blitter before returning, like the layer drawing calls (#141). GadTools
  text and string gadgets no longer draw their content a second time as a
  clipped label to their left (#143).

## [1.4.0] - 2026-12-03

### Changed

- Operands are evaluated in source order (#41, #55): call arguments left to
  right, the callee and the method receiver, binary operands, an index base
  before its index, struct and array literal operands, assignment targets,
  and compound assignment's old value. Module initializers follow the same
  order (#104). `assert` evaluates its condition, then its message, then
  tests the condition.
- Owned temporaries are released at the end of their statement (#56): a
  condition's temporaries right after each evaluation, before the body; an
  element loop's iterable when the loop ends. A statement that may hand a
  view onward keeps its temporaries until the function returns, as before.
- C names never collide with the headers, the runtime, or each other (#42,
  #61, #64). A local, parameter, struct field, or captured binding that is a
  C keyword, a reserved identifier, or a name the emitted unit's headers or
  runtime define is written with a `_0` suffix (`int` becomes `int_0`, `EOF`
  becomes `EOF_0`); every other name keeps its spelling, and the old `cl_`
  prefix for keywords is gone. Enum constants are emitted as their values
  instead of C macros. A user function or global that would spell a generic
  instance or a generated helper takes the `__user` suffix, and an `ffi`
  declaration that spells an emitted helper reports `E11101`.
- Every emitted function, initializer, lambda, and appended runtime file
  starts with its own `#line` directive, so a C compiler message names the
  right source line. `clorraine build`, `run`, and `emit` name sources inside
  the working folder relative to it: the emitted C no longer holds your
  absolute path, and an absolute and a relative invocation give the same C.
- `clipboardWrite` accepts only one well-formed IFF `FORM` and refuses
  anything else before opening the unit (#67); a raw write used to report
  success for a clip the device then dropped or padded. `clipboardClear` writes the empty
  `FTXT` clip instead of a zero-length one (spec section 14.18).
- Data inclusion is marked staged. The specification's chapter 13 now has the
  `staged` status, and `embed` in a constant context (a module `const`, an
  array extent, a `case` label, or an enum member value) reports the new
  staged diagnostic `E90006` ("'embed' is not yet supported") once, instead
  of `E10224` ("expression is not constant"); a `case` label no longer also
  reports `E10213`. `embed` anywhere else still reports `E10213`.
  Implementing `embed` is tracked in #158.
- Source nesting is bounded. A program may nest 1,024 levels deep (each
  parenthesis, operand, argument, element, statement with its block, chain
  element, `else if` arm, and nested template counts one level) and write
  types 64 levels deep. Deeper input reports `E20009` ("nesting is deeper than
  the compiler supports") once per file, on every route that parses source
  (`clc`, `--parse-only`, `clorraine build`/`run`/`emit`/`--doc`, and the
  language server). Programs nested deeper used to compile in release builds
  where the stack sufficed; they now fail.
- Instantiation is bounded. A generic function that calls itself with an
  explicit type argument wrapping its own type parameter (`g<W<T>>`,
  `g<T[1]>`, `g<raw T>` inside `g<T>`) reports `E10305`, as an inferred
  growing self-call already did. Explicit concrete arguments (`g<i32>`) and
  permutations (`g<U, T>`) stay allowed; their inferred forms still report
  `E10305`, as before. An instance whose type arguments are deeper than 96
  type levels or hold more than 1,024 type nodes, or a program with more than
  4,096 function and struct instances, reports `E10305` too, in the type
  stage or in the instance collection. Programs that recursed like this used to hang the
  compiler; programs past the caps used to compile.
- The language admits a field moved out of a temporary: `mk().a`,
  `mk().p.a`, `(c ? mk() : mk2()).a`, `Pair { … }.a`, or `(unsafe mk()).a`, as a
  `let` initializer, an argument, a return value, or a field initializer
  (spec chapters 3, 7, 14, and 16, decision O4). The compiler already
  accepted these; the spec now says so. A conditional with an owned-local
  arm moves out of that local, as before. A nested path of an owned local or
  a `take` parameter, and an element move (`xs[0].a`, `mka()[0].a`), stay
  `E10026`.
- A decimal integer literal that keeps its default `i32` type must fit it.
  `let a = 2147483648;`, `let c = 4294967296;`, an untyped local
  `const C = 3000000000;`, `$"{3000000000}"`, `[3000000000]`, and
  `-2147483649` now report `E10202`; they used to compile and wrap silently
  (or emit C that did not build). A literal that takes its type from an
  operand (`u + 4000000000` with `u: u32`), an annotation, a parameter, or a
  generic call's inferred argument is judged by that type, as before. A cast
  (`u32(2166136261)`, `raw u32(…)`, `E(…)`) converts the literal's value
  without a range check, as before. `-2147483648` still fits; hex and binary
  literals are unchanged.
- A written type larger than 2^31 − 1 bytes, the largest size the profile's
  `isize` holds on every profile, reports the new `E11202` ("type 'Big' is too
  large for profile 'host' (2147483648 bytes)") once: at a struct declaration
  whose own size is too large, or at the written array or generic instance
  that is. A use of a reported struct, or of a generic struct whose own field
  is reported, does not report again. Such written types used to compile and
  then fail the m68k C build (part of #172; a type that is never written, such
  as an inferred local or an instance created by a generic body, is not yet
  reported).
- An array extent that depends on itself reports `E10224` ("expression is not
  constant") at each extent of the cycle: a `sizeof` cycle
  (`struct A { x: u8[sizeof(A)]; }`, which used to report `E10226`, "array
  extent must be greater than zero"), a cycle through a nested `sizeof` or an
  array of pointers (`p: raw u8[sizeof(A)]`, stored inline), and an
  `offsetof` of a field that the extent itself moves
  (`struct A { v: u32; x: u8[offsetof(A, w)]; w: u32; }`). The last forms used
  to fold to a wrong length. An `offsetof` of an earlier field of the same
  struct, or of the field the extent is written in, still folds.
- A `sizeof` or `offsetof` in a constant of a generic instance whose layout
  counts more than 4,096 generic instances (the instance itself plus, along
  every path, the generic instances it holds by value), such as a branching
  generic chain `X_k<T> { a: X_{k-1}<A<T>>; b: X_{k-1}<B<T>>; }` 9 or more
  levels deep, reports `E10224`; it used to fold, in time exponential in the
  depth.
- A struct, fixed array, or generic instance that holds an owned value (a
  handle, a `Box`, or a closure) at any depth moves instead of copying. A
  copy then a use of one nested 32 or more levels deep now reports `E10020`, a
  module-level `let` of one reports `E11106`, the hook-callback ABI check
  rejects one, and a `borrow` parameter of one is passed by pointer in the
  emitted C, as for a shallower struct. These used to be accepted and to leak
  or free the owned value twice; the false `W10001` ("unnecessary lend of
  duplicable") on a `borrow` of such a value is gone too.
- A struct that contains itself by value reports the new `E10228` ("struct 'A'
  contains itself by value through 'A.b', 'B.a'") once per group of structs
  that hold one another by value, at the group's first struct in source order
  (modules by name, then declaration order; spec 07 STR-26, wording question
  #182). The path is never empty, however long the cycle; past the instance
  budget, a hop through a generic struct outside the cycle is named by the
  field that holds it. Such a cycle used to
  report `E10305` once per member, and a cycle of about 40 structs was not
  reported at all. A cycle through a type argument held by value
  (`struct A { w: W<A>; }`), or one that closes through changing arguments,
  moves from `E10305` to `E10228`; a cycle whose type arguments grow at every
  turn still reports `E10305`, now once.
- The 68000 stack-frame warning `W10004` counts the exact size of every
  parameter, local, and temporary at any nesting depth, and leaves out only a
  value whose size is unknown. It used to stay silent for a function with a
  struct nested more than 32 levels deep, or with any value of unknown size,
  so such functions can now warn.
- A `volatile` overlay held by value is reported with `E10207` at any depth,
  as a shallow one is, naming the overlay reached first in field order; one
  nested more than 32 levels deep used to be accepted as a value. The `Box`
  element rules (`E10227`, `E10207`, `E10306`) also hold at any depth: a box
  of a view that a type argument creates is reported at every instance that
  holds it, where instances past 32 levels used to go unreported.
- An owner whose type holds no view, pointer, or handle beyond its own owned
  values is released at the end of its statement at any depth, as a shallower
  one is (spec 03 D5). The checks that decide whether a value can keep a lend
  alive used to answer "yes" past 32 levels (8 levels for the `raw` pointer
  search), so a deep temporary such as `look(mk())` lived until its function
  returned. Any type that contains itself through a `Box` (a list or tree
  node such as `struct Node { t: Tok; next: Box<Node>?; }`) used to count as
  deep: its temporaries, passed to a `borrow` or plain parameter, are now
  released at the end of their statement too, and taking `&n` of one, or a
  `raw Node` pointer in the program, no longer makes the compiler keep every
  call's owners until the function returns.
- A drop of a large struct or fixed array is emitted through one generated
  `static` helper (`cl_drop__<type>`, `cl_drop_arr__<type>` for an array that
  releases more than 64 leaves, as a loop), and every drop of that type calls
  it. A struct whose inline drop would release more than 64 owned leaves or
  follow more than 32 nested fields gets a helper; a nested type with its own
  helper counts as one leaf, so emitted drop code grows linearly with the type
  graph. Small types keep their inline drops, and every program of the
  corpus, the examples, and the benchmarks emits the same C as before. The
  two helper prefixes join the reserved helper families, so a user symbol
  that starts with one takes the `__user` suffix, and an `ffi` declaration
  that spells an emitted helper is `E11101`.

### Fixed

- A value-position `++` or `--` on an integer is emitted without signed C
  overflow (#74), and a statement update through a dereference (`(*p)++`)
  is no longer silently dropped.
- Reassigning an owned value from an expression that reads the old value
  (a view of a `String` it owns, for example) no longer uses it after it is
  freed, and `continue` in an element loop over a fresh owning iterable no
  longer crashes.
- A module initializer keeps the runtime checks of a struct literal stored
  field by field in a `?:` arm (#116).
- Amiga interrupt servers (VBlank and ports) no longer stop the servers
  after them from running (#72).
- `cardPresent` and `cardStatus` no longer remove `card.resource` (#71), and
  `storeNonvolatile` no longer reads past the end of a slice whose length is
  not a multiple of ten.
- Layer drawing (`layerFill`, `layerClear`, `layerText`) waits for the
  blitter before it returns, so the program sees the drawing (#77). The
  screen capture reads 2.0+ colours correctly (#69), and sprites are blanked
  when their screen closes.
- Classic menu headers and items are laid out from the screen font instead
  of all drawing at one position (#78); the arrow pointer has a complete
  sprite image (#79); every GadTools gadget is attached, drawn, and freed
  (#70).
- `setCurrentDir` restores the directory the program started in on every
  exit, including a fault and Ctrl-C, and never unlocks the Shell's lock.
  The directory helpers allocate their `FileInfoBlock` aligned, and below
  Kickstart 2.0 device I/O goes through chip memory.
- Both installers say why the emulator and hello steps are skipped when the
  toolchain is not installed, and how to add it later (#98).
- The C name list holds `realpath` and `ptsname_r`, which glibc declares at
  file scope under `_FORTIFY_SOURCE`; Ubuntu's GCC turns that on by default
  from `-O1`. A local, parameter, field, or captured binding with either name
  is now written with the `_0` suffix, like any other header name.
- Array extents that use `sizeof`, `offsetof`, `len`, or a constant fold
  against final sizes whatever the declaration order: in struct fields,
  module `let` and `const` types, enum member values, and function parameter
  and result types (#170). A field used to get a too-small array (`u8 buf[4]`
  for a 12-byte type), a module array's `len` folded to 0, and a call into a
  parameter `u8[sizeof(B)]` declared before `B` was rejected with a false
  `E10200`.
- `sizeof` and `offsetof` of a struct nested more than 32 levels deep fold to
  its exact size and offset; they used to report a false `E10224` (#174).
- A struct, fixed array, or generic instance that holds an owned value more
  than 32 levels deep is released exactly once when it is moved, dropped, or
  passed to a generic function; it used to be treated as copyable, so it
  leaked or was freed twice (#161).
- A by-value cycle of 40 or more structs no longer crashes the compiler with
  a stack overflow; it reports `E10228` (#173).
- A struct with two or more recursive `Box` fields
  (`struct T { l: Box<T>?; r: Box<T>?; v: i32; }`), or with a function-pointer
  field that takes and returns it next to a recursive `Box`, compiles at once;
  it used to hang the compiler and the language server (#168).
- Passing a deeply nested generic value (`W<W<…<i32>…>>` or
  `W<W<…<String>…>>`) to a generic function, or emitting a local of a generic
  chain that wraps its argument over a `Box` leaf, no longer takes time that
  doubles per level (#162):
  `W^40<String>` through `pass<T>` takes about 0.6 s on a debug build, and 95
  levels, the instance limit, about 6 s. The emitter's store checks used to
  walk each wrapper's argument and then its field again (16 levels about
  5 s, 20 over 20 s).
- A struct field written as a deeply nested generic type
  (`s: W<W<…<i32>…>>`) no longer makes building the program's type facts
  take time that doubles per level; it took about 7 s at 20 levels.
- Polymorphic recursion through a `Box`
  (`struct L<T> { v: T; next: Box<L<L<T>>>?; }`) is accepted at the
  declaration, and a use of it reports `E10305`; the declaration used to hang
  the compiler. Growing recursion by value (`next: L<L<T>>`) with a use
  reports `E10305` once instead of hanging.
- A generic struct chain whose arguments branch at every level
  (`X_k<T> { a: X_{k-1}<A<T>>; b: X_{k-1}<B<T>>; }`) is checked in time bounded
  by the instance limit; 18 levels used to take over a minute (#174).
- A diamond-shaped struct with an owned leaf (`D_i { a: D_{i-1}; b: D_{i-1}; }`)
  is emitted in time and size linear in its declarations: 18 levels over a
  `String` take 0.01 s and 45 KB of C, where the drop code used to be written
  once per path (about 50 s; #174). A 4,000-struct chain emits drop lines
  under 4,095 characters, and six levels of four-element arrays of handles
  emit under 100 KB.
- Struct definitions are ordered in linear time: a 5,000-struct chain named
  against its dependency order is emitted in about 1.3 s; a 4,000-struct one
  used to take about 26 s (#171).
- A ring of structs that each own the next through a `Box` and point back
  through `raw` compiles in time linear in its length: 20,000 structs take
  about 5 s on a debug build; 1,000 used to give no answer within a minute.
  Boxed element types are recorded in a set instead of a scanned list.
- A struct that holds a growable array of itself
  (`struct Node { kids: Array<Node>; v: i32; }`) compiles, and a value of it
  is released through one helper that calls itself for each element; the
  compiler used to hang on the drop (#184).
- Deep nesting no longer crashes `clc`, `clorraine`, or `clorraine-lsp` with a
  stack overflow: the three binaries run the compiler on a thread that reserves
  512 MiB of stack (address space, not memory), and the parser stops at the
  nesting limit. A thread that cannot be started reports
  `error: cannot start the compiler thread: <reason>` and exits 1.
- Polymorphic recursion no longer hangs `clc`, `clorraine`, or the language
  server: mutual recursion (explicit or inferred), a struct that names itself
  at a larger argument through a `raw` field, and recursion that doubles its
  type (`P<T, T>`) each report one `E10305`; nested calls that double their
  type (`dup(dup(…))`) and struct declaration chains that do stop in the type
  stage.
- Nested array literals and `<` comparisons inside index brackets no longer
  make the parser exponentially slow: each speculative parse (a lambda at `[`
  or `(`, type arguments at `<`) is tried at most once per position, including
  inside template placeholders, and a placeholder's diagnostics are reported
  once, for the reading the parser keeps (a discarded reading used to report
  them early or twice).

## [1.3.0] - 2026-11-27

### Added

- Windows 11 x64: the CLI (`clc.exe`, `clorraine.exe`, `clorraine-lsp.exe`)
  and a PowerShell installer that runs the same five steps as on Linux:
  `powershell -ExecutionPolicy ByPass -c "irm <release>/install.ps1 | iex"`.
  The rc24 toolchain installs into `C:\ProgramData\Clorraine` after one UAC
  prompt; FS-UAE can be downloaded and verified on request.
- The VS Code extension `openlorraine.clorraine` is published on the Visual
  Studio Marketplace by the `publish-vscode` workflow (Trusted Publishing, no
  stored secret; a dry run by default; a release tag must match the compiler
  and extension versions).
- Extension: a `clorraine.driverPath` command for portable tasks, an "Open
  install guide" action on missing-tool errors, and a notice when the installed
  CLI is older than the extension.
- Starter projects' tasks run `${command:clorraine.driverPath}`, so a project
  works on any machine with Clorraine installed.

### Changed

- Both installers install the extension from the Marketplace by ID and
  reinstall an existing one, which moves an extension installed by the v1.2.0
  installer onto automatic updates. They look for `code` and `code-insiders`
  only, stop a VS Code call after five minutes, and carry on after any editor
  failure.
- The release has four assets (the Linux archive, the Windows zip,
  `install.sh`, `install.ps1`) and one `SHA256SUMS`; there is no VSIX asset.
  `make dist` no longer packages the extension.
- Acceptance records name the Marketplace extension (version, publish run,
  published VSIX SHA-256) and the in-person editor check.

### Fixed

- `savePublicScreen` and `showAlert` no longer call Intuition through a NULL
  library base before a screen or window is open (#59).
- Reading the clipboard finishes the read protocol, so a later write on the
  same handle no longer hangs (#60).
- Installed clip regions and AmigaGuide messages can no longer outlive their
  owner (#65).
- `drawText` on a screen clips at the bitmap edge instead of writing past it
  (#57).

## [1.2.0] - 2026-11-24

### Added

- `clorraine setup --toolchain PATH` validates the upstream AmigaPorts rc24
  root, checks both `nix20` and `nix13` link probes, and stores the canonical
  path in the XDG config.
- Native `build`/`run` selection through `--toolchain`, `CLORRAINE_TOOLCHAIN`,
  or the stored config. Host builds need no toolchain.
- `make toolchain-check TOOLCHAIN=PATH` builds hello, the portable corpus, and
  the freestanding program with the selected upstream compiler.
- Verified native FS-UAE runs: `run --emulator` validates FS-UAE 3.2.0+ and a
  512 KB Kickstart 3.1 A1200 ROM, stages a private A1200 directory drive, and
  proves success with the compiled wrapper's rc 0 plus status `ok`. A
  successful guest's output is printed or captured; a failed guest prints its
  output and is retained with its path.
- `make fs-uae-check KICKSTART=PATH [TOOLCHAIN=PATH]` runs hello, the four
  portable corpus programs, one A500-profile corpus program, and a return-1
  negative, and rejects a surviving FS-UAE or Xvfb process.
- A local Linux candidate: `make dist` writes the versioned archive,
  `install.sh`, VSIX, and `SHA256SUMS`; the installer checks the host and
  archive, activates side by side, and supports uninstall/purge. `make
  dist-verify` and `make dist-check` verify the candidate and its tests.
- The editor discovers `~/.local/bin`, uses `clorraine.toolchain.path`, and
  reads the removed `clorraine.sdk.path` once with a warning.
- VS Code Build, Run and Run in FS-UAE actions over the saved entry file and its
  imported sources, machine-scoped tool settings and Linux desktop guidance.
  WSL2/Remote-WSL and Windows access are outside v1.2.0.
- A read-only `clorraine/sourceFiles` language-server request with bounded,
  canonical saved-source selection for both hosted-Amiga profiles.
- The pinned SDK container keeps its marker-gated PATH lookup and FS-UAE host
  handoff for development. No release workflow or publication is part of this
  candidate.

### Changed

- Compiler, Cargo lock, extension and extension lock versions advance to 1.2.0.
- v1.2.0 is Linux x86_64 only. glibc 2.38 or newer is required; Ubuntu 24.04 is
  the minimum baseline. WSL2/Remote-WSL and native Windows/macOS access are
  outside this release and are not support claims.
- `--sdk-root` and `CLORRAINE_SDK` are removed. The old native SDK assembly and
  its native-driver suites are retired; the legacy handoff tests remain.
- The superseded native installer, support/distribution producers and tests,
  and their release workflows are removed after local acceptance. Retained
  licence/origin inputs, the notices, and the Docker SDK installer remain.
- Local acceptance: `make acceptance` installs the exact candidate into a fresh
  HOME, runs the verified FS-UAE matrix, and writes `evidence.json`;
  `make acceptance-check` validates the record against the candidate bytes and
  corpus goldens.
- The candidate uses a user-supplied rc24 toolchain and the Apache License 2.0
  with the Clorraine Output Exception; v1.1.2 remains published under MIT.
- `clorraine build --size` (and `run --size`) compiles with `-Os` and the same
  release processing as `--release`; it cannot be combined with `--release`,
  and `emit` rejects both. Host `.text` falls by up to 11.9%, while m68k
  `.text` is roughly neutral after section GC. `moves` net instructions rise
  31.3% under `--size`, so the mode is opt-in.
- Integer formatting writes decimal digits directly into the string block
  instead of calling `snprintf`: `strings` net instructions fall 2,964,051 →
  1,489,187 (−49.8%).
- Integer and bool template placeholders format directly into the destination:
  `strings` falls 1,489,187 → 1,221,232 net (−18.0%) and allocations fall
  6,003 → 2,003.
- Function-local constant scalar arrays use a block-scope `static const`
  template plus one `memcpy`, matching the module-level form: `local-table`
  falls 8.2% net and 3.9% `.text`; 1-byte elements keep the stores.
- Lowered bodies are indexed for emission instead of rescanned: `functions-8000`
  wall and CPU time fall 76%, `mixed-4000` 28%, and the driver 56%, with
  byte-identical emitted C.
- Growable buffers grow geometrically instead of by an exact size: `container`
  falls 223,504 → 56,814 net instructions (−74.6%), reallocations fall
  1,024 → 11, and `.text` grows 16 bytes.

### Fixed

- `text` takes exactly one argument (`E10308`); zero- and two-argument calls no
  longer reach codegen.
- Template placeholders reject null, non-formattable, and opaque values, are
  evaluated once in source order, and a zero-state `String` reads as empty;
  for-step owners and adopted aggregates are released in source order.
- Module-path precedence and owned `text(...)` arguments follow the language
  rules; generated `__cl_itmp` and template symbols cannot collide with user
  `ffi` declarations; calling a non-callable declaration is `E10309`.
- A declared function named `cl_lambda_<site>` no longer takes a lifted
  lambda's body; generic instances, slice types, and the move-only fill
  diagnostic resolve the declared body correctly.
- The hosted-amiga shim declares `UnlockPubScreen` with the NDK prototype
  (`CONST_STRPTR`, `struct Screen *`), removing vbcc warning 68 from the
  emitted C; generated code is unchanged.
- Qualified module references no longer omit compiler-accepted user modules, and
  editor actions stop when a relevant saved source changes during selection.
- Missing-tool guidance points at `clorraine setup --toolchain PATH` instead of
  the retired container-only SDK path.

### Not yet

- Acceptance evidence and the legacy-pipeline removal are later phases. The
  local installer/archive, VSIX, and verified FS-UAE runner are implemented; no
  release asset is published.

## [1.1.2] - 2026-11-11

### Changed

- Eligible module-level constant scalar array initializers (2- or 4-byte
  non-float leaf, complete guard-free constant list, at least 16 elements and
  64 bytes, no `volatile`) emit one read-only data template and one copy
  instead of one store per element. Byte, short/empty lists, `const`, fill,
  multi-extent, struct/view/float, and freestanding arrays keep the stores. Isolated under the
  old flags, `lookup` net instructions fell 13,653 → 9,470 (−30.6%), `.text`
  117,440 → 92,976 (−20.8%), and emitted C 474,430 → 340,503 bytes (−28.2%).
  Against v1.1.1 on `hosted-amiga`, with the shipped flags applied to both
  trees, `lookup` `.text` fell 64,328 → 39,904 (−38.0%) and the binary
  82,544 → 41,740 (−49.4%).
- Release programs on Linux host, `hosted-amiga`, and `hosted-amiga-13` build
  with `-O2 -ffunction-sections -fdata-sections -Wl,--gc-sections -s`; the two
  GCC release rows in `spec/17-codegen.md` §13 match. Release programs are
  stripped; debug builds, freestanding, and non-Linux host program builds keep
  symbols. The same-compiler flag audit measures the five `hosted-amiga`
  scored benchmarks at `.text` 57.1–69.3% and binaries 64.2–74.7% smaller;
  host binaries fall 20.6–36.5%; the `hosted-amiga-13` audit set falls
  49.1–88.9% in `.text`. Calibration falls 3,372 → 2,928 instructions on 2.0
  and 3,348 → 2,947 on 1.3. Scored net instructions are unchanged by the
  flags.
- The constant-array template uses a collision-free symbol, so it cannot
  shadow a user `ffi` symbol. The collision existed only in unreleased builds.
- The Linux x86_64 tarball contains `clc` and `clorraine`, not
  `clorraine-lsp`; build the server from source with
  `cargo build --workspace`.

### Verification

`make check`, `make asan`, `make ubsan`, `make corpus-amiga`,
`make differential`, `make bench-shape`, `make bench-base COMMIT=v1.1.1`,
`make bench`, `make bench-compare REQUIRE="lookup:instructions:20
lookup:text:20"`, `make bench-flags`, `make verify`, and `make vscode-check`
pass for v1.1.2. `make verify` prints `verify: all legs passed`.

## [1.1.1] - 2026-11-09

### Fixed

- A function-body nested fixed-array fill into `volatile` storage now stores
  each element through the volatile lvalue instead of calling `memcpy`. The
  fix covers fill rows, place-valued and impure prefix rows, and run-time
  indexed elements. Accepted source such as `volatile let g: i32[8][9]` with
  `g = [; [; 0]];` now builds under strict C on host, m68k GCC, vbcc, and the
  freestanding profile.

### Changed

- The generated-C benchmark closeout: the matrix benchmark's nested zero fill
  compacts to one `memset`, reducing streamed guest instructions by 9.6% and
  `.text` by 5.0% on that benchmark, with no scored regression.

### Verification

`make check`, `make asan`, `make ubsan`, `make corpus-amiga`,
`make differential`, `make bench-shape`, `make bench-compare`, and
`make verify` pass for v1.1.1. `make verify` prints `verify: all legs passed`.

## [1.1.0] - 2026-11-08

### Added

- `hosted-amiga-13` profile for a stock A500 with Kickstart 1.3: 68000 code,
  OCS video, 512 KB chip memory, and the libnix `-mcrt=nix13` C runtime.
- Amiga SDK registry and Bundles 0-9: native video, sprites, audio/input,
  text/fonts/layers, DOS and ILBM, Intuition, Exec and devices, Workbench
  services, optional services, and Picasso96 RTG.
- Built-in `Box<T>` with generated recursive drop glue and the `boxNew`,
  `boxSet`, and `boxWith` standard-library surface.
- Ordinary Clorraine functions as `freedBy` deleters, so application types can
  own a recursive resource without an `ffi` block.
- C-hook trampolines for capturing lambdas: a synchronous `ffi` hook can call a
  capturing callback through a caller-stack environment and a plain C function
  pointer.
- Deterministic differential fuzzer with committed seeds, seed goldens, and a
  host/m68k/sanitizer matrix.
- UBSan verification leg (`make ubsan`) with an active-leg overflow probe.
- Benchmark harness and generated-C optimization suite: emitted size, m68k
  section sizes, host time, and the streamed `vamos` instruction count.

### Changed

- Generated C is optimized against measured benchmarks. The sieve benchmark
  reduces streamed guest instructions by 31.6%, `.text` size by 24.4%, and
  emitted C size by 36.6%.
- The A500/Kickstart 1.3 profile is part of the standard verification matrix.
- The compiler robustness closeout fixes six latent defects and the enum
  conversion path, and adds cross-toolchain shape and fault gates.

### Specification

- Approved v1.1 amendments: `Box<T>` (`P7a`), ordinary `freedBy` deleters
  (`X1`/`X1a`), and synchronous C-hook trampolines (`L5`).
- `E11215` faults a stored capturing callback invoked after its hook returns.
- The A500/Kickstart 1.3 capability baseline is recorded in the profile
  chapter.

### Verification

`make check`, `make asan`, `make ubsan`, `make corpus-amiga`,
`make differential`, `make bench-shape`, and `make verify` pass for v1.1.0.
`make verify` prints `verify: all legs passed`.

## [1.0.0] - 2026-11-04

### Added

- v1.0 specification freeze: chapters 00-17 and appendices A/B are `stable (v1.0)`.
- `std.amiga.exec`: private message ports, `NewMessage`/`Message`, signals, put/get/reply,
  and release operations.
- Hosted-amiga acceptance programs: `exec-self-test`, `message-drop`, and the MIT Hamurabi port.
- Developer tooling: `--explain CODE`, `--diagnostics=json`, and the canonical TextMate grammar
  under `editors/`.
- MIT licence, release checklist, known-limitations document, and third-party notices.
- Host-only CI workflow, `make asan`, and `make differential`.

### Fixed

- Release-blocking ownership, drop, nullability, and emission residuals from the
  production-readiness hardening phases.
- Driver behavior on a bare host: host-profile builds and `emit` no longer require the SDK marker.
- `make differential` argument forwarding: `DIFF_ONLY`/`OUTDIR` are passed through the container
  environment, never interpolated into the shell command.

### Verification

`make check`, `make verify`, `make asan`, and `make differential` pass for v1.0.0.
