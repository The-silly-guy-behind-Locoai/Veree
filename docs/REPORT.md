# Report

Phases 1 to 9 of docs/PLAN.md are done, apart from the items listed under "What does not work yet". The compiler in Rust is in crates/, and the same toolchain written in Veri is in selfhost/. Before each commit `cargo test`, `cargo clippy --all-targets -- -D warnings` and `cargo fmt --check` pass on the exact files committed.

## What works

- **The language:** everything in docs/PHASE1.md, plus methods, generics, modules, packages, traits (on built-in types too), function values, refinement types, state types, units, linear types, secrets, untrusted text, effects, tasks with locks and channels, views, macros, and `unsafe:` blocks with trusted contracts.
- **Contracts,** checked at run time, proved by Z3 (`veri prove`), left out of the build once proved (`--proved`), explained in English (`veri explain`), tested for strength by mutation (`veri check --strength`), and exported to Lean (`veri export --lean`).
- **Targets:** C (with real threads if asked), WebAssembly, JavaScript, HTML pages, native code for AArch64 and x86-64, and LLVM.
- **Memory:** the C both compilers write frees arrays by ownership, with no garbage collector.
- **The toolchain in Veri** (selfhost/veri.vr): lexer, parser, formatter, checker, interpreter, prover, every tool and every target. It compiles itself, and the compiler it makes writes the same C again.

## How it is checked

- Every golden run program and example runs in the interpreter and in each target, and must print the same text, errors and exit code.
- The tools in Veri are compared with those in Rust on the repository's own files: the same diagnostics to the character, the same trees, layouts and reports. The two provers agree on which goals hold, except that a hard goal may be refuted by one and undecided in the other.
- The programs in tests/golden/free are built with AddressSanitizer and checked with `leaks`, once with each compiler. While the freeing was written, every golden run program and example also ran under AddressSanitizer, built by each compiler.
- Lean checks the exported proofs in tests/golden/export and tests/golden/certified on machines that have it.

## What does not work yet

- **Some memory is kept until a C program ends:** cells that keep each other in a ring, and the arrays inside function values (decisions 279, 286 and 293). Strings, cells, channels and all other arrays are freed.
- **WebAssembly and native code** give memory back at the end of calls and of each iteration of a loop (decision 300), but not in code that stores text or boxes in shared cells, and not before the end of a loop that goes over an array it changes. JavaScript has its garbage collector.
- **Lean:** every exported theorem and loop lemma of the examples is proved. One fixed tactic does it, so it can miss a true contract in another program; the proof is then `sorry` and is reported, never accepted. Functions with effects, floats or types that hold themselves are not exported.
- **Not every check in the examples is proved by Z3.** Some can really fail on extreme inputs (`fib` overflows for a large `n`). `veri prove` lists them, and they stay in the program as checks at run time.
- **The prover** models string contents only in part (lengths, bytes read with `s.byte(i)`, where characters start, the pieces of interpolated text, and that texts with the same bytes are equal, but not `Str.join`, text in compared arrays, or which bytes make one character), does not model `==` on values holding arrays or floats, or float `%`. Float goals are quick when they follow from bounds of rounding (decision 306) and slow when they need the exact bits. These are reported as undecided (V0301), never as proved.
- **Pages** are tested in WebKit on macOS, under Node.js with a stand-in DOM, and against the interpreter; not in Chrome or Firefox.
- **WASI** modules (decision 303) use preview 1, not components, and cannot start programs or use the network.
- **The network:** servers speak plain HTTP and close each connection after its reply (no TLS, no WebSockets); a client on macOS uses TLS 1.2, not 1.3 (decisions 310 and 311). The interpreter in Veri does not run network functions. `veri check` is not incremental, on purpose (decision 304).

## What to do next

Nothing is planned. What is open is listed above; of it, the prover's knowledge of `Str.join` and of whole characters would let `std.text` be proved completely.

The rest of this report is a history of the phases, each with what it left for later.

## Phase 2

**P2.1, `veri prove`** (crates/veri-prove, decisions 76 to 82): Z3 over SMT-LIB proves, function by function, that every runtime check can never fail. That covers each `requires` at each call, `ensures`, loop invariants and `decreases`, `assert`, integer ranges, division by zero, and index and slice bounds. Each unproved goal is an error with a counterexample in Veri syntax. Loops are cut at their invariants with the same timing as the interpreter. Arrays are a heap model with frame rules, so `push` through an alias is seen without forgetting everything at each call. In examples/, clamp, max_of, point, queue, shapes and ledger proved completely then. The rest failed on real gaps: `fib` overflows for large `n`, `gcd`'s `ensures` needs a fact about divisors, and sums of unbounded inputs can overflow. Known limits: string contents beyond lengths and bytes, `==` on values holding arrays or floats, and float `%`, are not modeled (V0301); call depth is not proved; and a loop that changes arrays reached through other arrays forgets the whole heap.

**P2.2, erasure and found tests** (decisions 83 to 86): `veri build --target c --proved` leaves out every check whose goals were all proved (ledger: all 15). The differential test builds every program that way too and requires output identical to the interpreter's. Every counterexample that can be written as a call is replayed in the interpreter, so the hint tells a real bug ("running `next(2147483647)` traps: integer overflow") from a weak spec ("running `gcd(2, 3)` does not trap"). `veri prove --save` keeps confirmed calls in `tests/found/`, and `veri test` reruns them.

**P2.3, explain and strength** (decisions 87 to 89): `veri explain` prints each contract as an English sentence from fixed templates. `veri check --strength` flips comparisons, moves literals by one, swaps branches, deletes assignments and returns constants in proved functions, then proves each changed function again. On the examples it finds real weak specs (ledger's `total` promises only a range, so deleting the addition still proves) and equivalent changes (clamp's boundaries), which a `.strength` review file records once.

## Phase 3

**P3.1, effects** (decisions 90 to 92): every function's effects (`io` for printing, `diverge` for a loop without `decreases`) are inferred. A `pub fn` lists exactly its effects after `!`, and a function without `!` is pure. Contracts may call only pure functions, so a `--proved` build prints exactly what the interpreter prints.

**P3.2, refinement types** (decisions 93 to 95): `type Percent = i64 where 0 <= self <= 100` is checked wherever a base value becomes a `Percent` and is read as an `i64` everywhere. `veri prove` proves each check and assumes the predicate for every value it receives, so `fn head(xs: NonEmpty) -> i64: xs[0]` needs no `requires`. examples/grades.vr proves completely.

**P3.3, traits** (decisions 96 to 99): `trait` with signatures and `law`s, `impl Trait for Type:`, and bounds on generic functions, monomorphized like the rest of the generics, so trait calls cost nothing. `veri prove` proves each law for each `impl`.

**P3.4, ownership and borrows** (decisions 100 to 104): every array has one owner. Binding, assigning, passing or returning a value that holds one moves it, and a moved local cannot be used again. `x.clone()` copies explicitly. Parameters are owned, `&T` or `&mut T`, and each call writes the borrow it makes (`f(&xs)`, `g(&mut xs)`). `&mut self` methods change values in place. Borrows live for one call, so no lifetimes are needed. Because nothing aliases, the interpreter's copy-in/copy-out and C's pointers agree, and the prover can assume that arrays reached through different parameters are distinct. examples/queue.vr now uses `&mut self`, and examples/inventory.vr proves completely. Known limits: only whole locals move (taking a field out needs `.clone()`), and a borrowed array cannot be replaced whole.

**P3.5, units of measure** (decisions 105 to 107): `f64[m]`, `i64[cents]` and `f64[kg*m/s^2]` are checked by dimensional analysis. `+` and comparisons need equal units, `*` and `/` combine them, and a literal takes the unit it is expected to have. Units are declared with `type usd = unit`, attached with `f64[m](x)` and removed with `.raw`. They are erased after checking, so they cost nothing and no backend changed. Printed measures show their unit. examples/fuel.vr proves completely. Not yet: conversions between units of one dimension (`d.to[ft]()`) and `Decimal`.

**P3.6, checked floats** (decisions 108 and 109): `==` and `!=` never compare floats, or values holding them (V0137). `a.near(b, tolerance)` is the comparison, and it is false for NaN in both backends. The prover models IEEE doubles exactly, which makes float arithmetic goals slow: many come back undecided. Not yet: `Finite[f64]` for ordering.

**P3.7, state types** (decisions 110 to 112): `type Order[S: Cart or Paid or Shipped]:` makes each state its own type through monomorphization, so `ship(o)` on an unpaid order does not compile. State values move, so an order cannot be used in its old state after a transition. Functions and `impl` blocks generic over `S` work in every state. examples/orders.vr proves completely. Not yet: methods for one state, and states on sum types.

**P3.8, linear and must-use types** (decisions 113 to 116): `@linear type Transfer:` values must be used up exactly once. The ownership pass tracks live linear locals through every path and reports one dropped at a return, at the end of a function or loop iteration, or by being overwritten. Only functions in the type's own `impl` may drop its values. `@must_use` types join Option and Result. examples/transfer.vr proves completely.

**P3.9, secret values** (decisions 117 to 120): `Secret[T]` is a type that only flows into other secrets. Arithmetic, indexing with a plain index and loops keep values secret. Branching, indexing by a secret, ordering, `==`, division and printing are V0139, and `a.ct_eq(b)` is the one way to learn something (constant time in C). Contracts may compare secrets, so the prover can bound them. Secrets are erased before the backends, but counterexamples are still written as `Secret(5)`. examples/vault.vr proves completely. Not done: wiping memory on drop.

**`rand` and `clock`** (decision 198, added after phase 6 began): `random(lo, hi)` and `now()` are effects, drawn in every backend from the same seeded generator, so runs with `VERI_SEED` repeat exactly and the differential test still compares every target. Tests fix the seed and the clock; traces keep both for replay.

**P3.10, resource contracts** (decisions 121 to 124): `ensures alloc 0` is checked over the call graph. `steps` is a contract name for loop iterations plus calls: it is counted by both backends (not while contracts run, so `--proved` builds agree) and followed symbolically by the prover, which knows simple loops exactly. examples/adler.vr proves `steps == data.len` and `alloc 0` for Adler-32. Not done: `stack <= n`, and automatic step bounds for loops with calls or nested loops.

**P3.11, proof levels** (decisions 125 to 127): `@level sketch|checked|proved` on a file's first line. `sketch` relaxes formatting and the `_` rule. `proved` code must finish, and `veri build` proves it, fails on any unproved check there, and leaves its proved checks out. Calls go only to the same level or higher, and calls into `proved` code from below keep their runtime `requires` checks. examples/invoice.vr uses a proved money module.

**P3.12, untrusted input** (decisions 128 to 130): `read_line()` reads input as `Option[Untrusted[Str]]`. Untrusted text stays untrusted through slices and interpolation, and becomes HTML, SQL, a shell word, a path or a number only through the escaping and validating functions, which the interpreter and the C runtime implement alike. Golden and differential tests feed `NAME.in`. examples/guestbook.vr escapes hostile input. With this, the phase 3 list in docs/PLAN.md is complete. Still not done: memory wiping for secrets, `stack <= n`, and the safe types' sinks (there is no database or shell to send them to yet).

**P4.1, WebAssembly** (decisions 132 to 138): `veri build --target wasm` writes a `.wasm` module, encoded by the compiler itself, and a small Node.js runner that supplies output, input, traps and float formatting. Values live in linear memory; struct boxes are copied before a field is written, so they behave as values without copying on every assignment. All 79 golden run programs and examples print exactly what the interpreter prints, traps and exit codes included, with and without `--proved`. WASI and giving memory back came later (decisions 300 and 303). Not done: the shared VIR the spec describes.

**P4.2, JavaScript** (decisions 139 to 141): `veri build --target js` writes one self-contained ES module for Node.js, with `i64` as `BigInt` and strings as UTF-8 bytes. Its Node.js host is shared with the WebAssembly runner (now `NAME.wasm.mjs`). All golden run programs and examples print exactly what the interpreter prints, with and without `--proved`. Later, pages run in browsers (P6.1), and `--proved` builds use `Number` where every `i64` is proved small.

**P4.3, native code** (decisions 142 to 144): `veri build --target native` compiles the program's WebAssembly module ahead of time to AArch64 assembly and links it with a small C host, on arm64 macOS and Linux. All golden run programs and examples print exactly what the interpreter prints, with and without `--proved`. Later: x86-64 (`--arch x86-64`) and LLVM (`--target llvm`), whose optimizer allocates registers. Not done: Cranelift.

## Phase 5

**P5.1, `veri context`** (decisions 145 and 146): prints the declarations a task needs, as the formatter prints them, with each function's body cut down to its contracts. Given a symbol, it follows the names that symbol uses: called functions as headers, types and traits with their `impl`s.

**P5.2, `veri diff`** (decisions 147 and 148): compares two versions of a file declaration by declaration and separates spec changes from code changes. Whether an `ensures` got weaker or a `requires` stronger is decided by Z3, with an example input, and the smallest allowed version bump follows.

**P5.3, `veri grammar`** (decision 149): the grammar of canonical Veri as GBNF over characters, indentation included, for inference engines that constrain decoding. A test checks every canonical file in the repository against it with an Earley recognizer. Later (decision 194), `veri ast --json` writes the syntax tree as nested JSON and `veri fmt --from-json` reads a program back from it; a round-trip test covers every program in the repository.

**P5.4, anti-slop rules** (decisions 151 to 156): unused locals, parameters, bindings, imports and private functions, empty bodies and filler comments are errors, and warnings at `sketch`. Later additions: every `pub fn` without effects needs `ensures` or `examples:`; `todo()` (decision 192) traps when reached, is unproved for `veri prove` and is allowed only at `sketch`; copied function bodies and one-use wrappers (decision 193).

**P5.5, record and replay** (decision 158): `veri run --record` saves the input a run read and what it printed; `veri replay` reruns the program as it is now and reports the first difference.

**P5.6 and P5.7, packages** (decisions 159 to 166): `veri.toml` names a package and its dependencies, each dependency may use only the effects its user's manifest allows (`veri approve` adds one), and `veri publish` picks or checks the version bump from the public specs, as `veri diff` does. `veri new` starts a package that already passes its tests.

**P5.8 and P5.9, examples and property tests** (decisions 167 to 173): `examples:` lines and `test "name":` blocks run with `veri test`; every function with an `ensures` is also called 100 times with generated arguments.

**P5.10 and P5.11, tasks and the explorer** (decisions 175 to 183): `scope:` and `spawn:`, `Shared[T]` cells and locks, with lock misuse trapping in every backend. `veri check --explore` runs the tasks in every order with up to two changes from the default and reports a lost update, a deadlock or an order-dependent result, with the order that causes it. Later, `Channel[T]` (decision 196) carries values, arrays included, from tasks back to the code that ran them. Lock levels (decision 197) came later too: `Lock[n]` locks are taken in increasing order of level, checked at compile time through calls. Real threads came later in C (`--threads`).

## Phase 6

**P6.1, the view layer** (decisions 184 to 191, 195): `style`, `theme:` and `view` declarations, built by `veri build --target web` into one HTML page: scoped CSS, the program's functions from the JavaScript backend in a browser mode, and a small runtime that redraws after each event and keeps states by place. Each view expression and click handler is an ordinary checked function, pure, with only handlers changing states, so the checker and the JavaScript backend were reused unchanged. The checker enforces WCAG AA contrast, `alt` text on images, labels on inputs and links to views that exist. Pages are tested under Node.js with a stand-in DOM that clicks and types through them; examples/todo.vr is a to-do list. Views in modules came later (decision 203). The interpreter draws views too, and a test compares every page with it. Every page is also run in WebKit (decision 298).

**P6.2, proof export** (`veri export --lean`, decisions 278, 280, 281 and 309 for the latest parts): pure functions over integers, booleans, text, structs, sum types and arrays become Lean 4 definitions, loops become helpers with invariant lemmas, and each `ensures` a theorem that Lean checks again. Code at `@level certified` builds only when Lean accepts all of it. Not done: Rocq and Isabelle.

**Smaller additions after P6.1.** `random(lo, hi)` and `now()` (decision 198) with the effects `rand` and `clock`: one seeded generator gives the same numbers in every backend, tests fix the seed and clock, and traces keep both, so a replay sees the same draws. `s.byte(i)` (decision 200) reads a string's bytes, with a bounds check the prover models. `veri grammar --json-schema` (decision 199) describes the syntax trees of `veri ast --json`, so a model can be held to well-formed trees as well as to the GBNF.

**The standard library** (decisions 201 and 202) is written in Veri and built into the compiler: `std.math` (proved completely), `std.text` (find, split, trim, replace, ...) and `std.collections` (`Map`, `Set`). Each module is held to the rules of any program file by the compiler's own tests: format, grammar, no anti-slop warning, examples and property tests, and proof. Those tests found a weak spec on the first run (`sign`'s `ensures` could overflow). File access came later as built-in functions with the effect `fs` (P7.8). `Map` and `Set` are hashed (decision 287), and `std.http` fetches pages (decision 290). Not done: TLS, and text case and parsing beyond `to_i64`.

**Trust and determinism** (decisions 203 to 205). Views and styles can live in modules (`pub view`, used as `parts.Counter(...)`). The prover now limits each Z3 check by Z3's deterministic work count instead of a time limit, so the same goals are decided on any machine. `unsafe:` blocks, which must start with `trusted ensures` lines, let code the solver cannot follow sit inside proved code: the prover assumes the lines, every run still checks them and the block's own runtime checks, and `veri trust` lists each block. Not done: imported theorems and foreign functions in the trust report, and `veri trust --diff`.

## Phase 7

**The toolchain in Veri** (selfhost/): each stage was rewritten in Veri and compared with the Rust one on every file in the repository, from the lexer (P7.1) to the checker (P7.4, P7.5) and the C backend (P7.6). Built once by Rust, the compiler compiles itself to the same C (P7.7). `read_file`, `write_file`, `run_program` and `program_args` (P7.8) let it be a real command-line program, and selfhost/veri.vr (P7.9) has every command. `VERI_DRIVER=veri` makes the `veri` binary hand its command line to it.

**What the port found.** Comparing two compilers found errors in both. The latest: work done to check an `assert` counted as `steps` in the C written in Veri, so a correct `ensures steps < 3` could trap.

## Phase 8

**Macros** (P8.1 to P8.3): template macros copy a block or an expression with the names they declare kept apart. A `macro fn` is an ordinary pure function that runs in the compiler and gives code, as text or as a `Syntax` tree written with `quote:`. Expanded code is checked like any other, and `veri expand` shows it.

## Phase 9

**Function values** (P9.1): `fn(x: i64) -> i64: x + n` copies what it captures. The checker turns each function type into a sum type and a function that calls it, so no backend needed new code.

**The proof cache** (P9.2) keeps Z3's answers by the exact text of the question, so proving again asks only about what changed.

**Smaller parts** (P9.3): `collections.filled`, traits on built-in types, sum types and arrays in the Lean export, and freeing arrays in C (decision 279), in the C of both compilers.
