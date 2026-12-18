# Phase 1 report

Phase 1 is done: milestones M0 to M5 are ticked in docs/PLAN.md, `cargo test` and `cargo clippy --all-targets -- -D warnings` pass, and every program in examples/ gives byte-identical output under `veri run` and `veri build --target c`.

## What works

- **The whole phase 1 language** from docs/PHASE1.md: `let`/`var`, the five primitive types and `()`, arrays, structs, sum types with exhaustive `match`, `Option` and `Result`, distinct types, string interpolation, all four `for` forms with `break`/`continue`, `if`/`elif`/`else` as an expression, and explicit conversions (`i64(x)`, `x.try_into[i32]()`).
- **Contracts at runtime:** `requires`, `ensures` (with `result` and `old(x)`), `invariant`, `decreases`, `assert`, `forall`/`exists`. Each failure names the clause and its source text.
- **Runtime safety:** integer overflow (including `i64` minimum `/ -1`), division by zero, out-of-bounds indexing and runaway recursion stop the program with a precise message and exit code 101.
- **The one-way rules:** each ruled-out form (`while`, `x++`, ternaries, a final `return`, `+` on strings, implicit conversions, ignored results, `_` on own sum types, unformatted code) is rejected with a hint at the canonical form. Habits from other languages (`&&`, `;`, `f"..."`, `null`, `True`, `range(n)`, `len(xs)`, lambdas) get targeted hints too.
- **Tools:** `veri tokens | ast | fmt [--check] | check [--json] | run | build --target c`. Diagnostics carry stable codes (V0001 to V0200) and render as text (ariadne) or JSON.
- **Formatter:** one canonical layout. It rewrites `x = x + e` to `x += e`, removes a final `return` and redundant parentheses, inlines one-line blocks that fit in 80 columns, and breaks long lists one item per line. It is idempotent, which a test checks.
- **Two backends that agree:** the interpreter defines the semantics. The C backend emits one self-contained C11 file with no undefined behavior that compiles warning-free under `-Wall -Wextra -pedantic`. It evaluates strictly left to right, prints the same trap messages, and formats floats the same way. 33 test functions cover 98 golden programs (106 snapshots) plus the 7 examples. The differential test compares stdout, stderr and exit code for 33 programs, traps included.

## What doesn't work yet

Updated after M8. M6 added growable arrays (`push`, `pop`), slices, `Str` length and slicing, `Str.join`, structural `==` on every type, `is`, `implies`, parser error recovery, formatter breaking of long conditions and headers, and exact float printing in C. M7 added methods (`impl Type:`) and generic functions and types; M8 added modules (`module`, `use`, `pub`). What is still missing:

- **Phase 2 is done:** proving, erasure, found tests, `veri explain` and the spec strength check (see "Phase 2" below). There are no `@level`s per module yet, and no `examples:` blocks.
- **No packages:** modules are found next to the main file; there is no manifest, versioning or `@level` per module yet.
- **No closures,** and traits cannot be generic or implemented for built-in types (decision 96).
- **No `[x; n]` array literal,** and the C backend never frees arrays (allowed for now).
- **The parser recovers only between top-level items,** not inside a function body.

## The three best next steps toward phase 2

1. **Prove contracts with Z3.** This is the heart of phase 2. Translate each function's typed AST into verification conditions: weakest preconditions over the existing `TExprKind`, loops cut at their `invariant`s, `decreases` for termination, integers as bounded bit-vectors or as integers with overflow side conditions. Report each unproved clause as a diagnostic with a counterexample. The typed AST already keeps every contract with its span and source text, and `old(...)` values are explicit locals, so the encoding can start from what exists.
2. **Drop proved checks, and save counterexamples as tests.** Once a clause is proved, the interpreter and C backend can skip its runtime check; a decision table per contract keeps the two backends in step, and the differential test still guards them. Each counterexample Z3 finds becomes a golden run test, so failures found by the prover become permanent regressions. This also delivers the spec's `veri explain`.
3. **Grow the core so real programs can be specified.** Add growable arrays (`push`, slices, `[x; n]`) and `Str` length and indexing, with bounds as contracts (`requires i < xs.len`) that phase 2 can then prove. Add structured fix-its: each diagnostic's hint as a machine-applicable edit in the JSON. These are the smallest additions that let the examples become realistic verification targets and let an AI close the write, check, fix loop without a human.

## Phase 2

**P2.1, `veri prove`** (crates/veri-prove, decisions 76 to 82): Z3 over SMT-LIB proves, function by function, that every runtime check can never fail. That covers each `requires` at each call, `ensures`, loop invariants and `decreases`, `assert`, integer ranges, division by zero, and index and slice bounds. Each unproved goal is an error with a counterexample in Veri syntax. Loops are cut at their invariants with the same timing as the interpreter. Arrays are a heap model with frame rules, so `push` through an alias is seen without forgetting everything at each call. In examples/, clamp, max_of, point, queue, shapes and ledger prove completely. The rest fail on real gaps: `fib` overflows for large `n`, `gcd`'s `ensures` needs a divisibility invariant, and sums of unbounded inputs can overflow. Known limits: string contents, `==` on values holding arrays or floats, and float `%` are not modeled (V0301); call depth is not proved; and a loop that changes arrays reached through other arrays forgets the whole heap.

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

**P4.1, WebAssembly** (decisions 132 to 138): `veri build --target wasm` writes a `.wasm` module, encoded by the compiler itself, and a small Node.js runner that supplies output, input, traps and float formatting. Values live in linear memory; struct boxes are copied before a field is written, so they behave as values without copying on every assignment. All 79 golden run programs and examples print exactly what the interpreter prints, traps and exit codes included, with and without `--proved`. Not done yet: WASI (the module needs the runner), freeing memory, and the shared VIR the spec describes.

**P4.2, JavaScript** (decisions 139 to 141): `veri build --target js` writes one self-contained ES module for Node.js, with `i64` as `BigInt` and strings as UTF-8 bytes. Its Node.js host is shared with the WebAssembly runner (now `NAME.wasm.mjs`). All golden run programs and examples print exactly what the interpreter prints, with and without `--proved`. Not done yet: browsers (the module uses `node:fs` for output and input), and `Number` for `i64` values proved small.

**P4.3, native code** (decisions 142 to 144): `veri build --target native` compiles the program's WebAssembly module ahead of time to AArch64 assembly and links it with a small C host, on arm64 macOS and Linux. All golden run programs and examples print exactly what the interpreter prints, with and without `--proved`. Phase 4 is complete. Not done yet: x86-64, register allocation, and Cranelift or LLVM.

## Phase 5

**P5.1, `veri context`** (decisions 145 and 146): prints the declarations a task needs, as the formatter prints them, with each function's body cut down to its contracts. Given a symbol, it follows the names that symbol uses: called functions as headers, types and traits with their `impl`s.

**P5.2, `veri diff`** (decisions 147 and 148): compares two versions of a file declaration by declaration and separates spec changes from code changes. Whether an `ensures` got weaker or a `requires` stronger is decided by Z3, with an example input, and the smallest allowed version bump follows.

**P5.3, `veri grammar`** (decision 149): the grammar of canonical Veri as GBNF over characters, indentation included, for inference engines that constrain decoding. A test checks every canonical file in the repository against it with an Earley recognizer. Later (decision 194), `veri ast --json` writes the syntax tree as nested JSON and `veri fmt --from-json` reads a program back from it; a round-trip test covers every program in the repository.

**P5.4, anti-slop rules** (decisions 151 to 156): unused locals, parameters, bindings, imports and private functions, empty bodies and filler comments are errors, and warnings at `sketch`. Later additions: every `pub fn` without effects needs `ensures` or `examples:`; `todo()` (decision 192) traps when reached, is unproved for `veri prove` and is allowed only at `sketch`; copied function bodies and one-use wrappers (decision 193).

**P5.5, record and replay** (decision 158): `veri run --record` saves the input a run read and what it printed; `veri replay` reruns the program as it is now and reports the first difference.

**P5.6 and P5.7, packages** (decisions 159 to 166): `veri.toml` names a package and its dependencies, each dependency may use only the effects its user's manifest allows (`veri approve` adds one), and `veri publish` picks or checks the version bump from the public specs, as `veri diff` does. `veri new` starts a package that already passes its tests.

**P5.8 and P5.9, examples and property tests** (decisions 167 to 173): `examples:` lines and `test "name":` blocks run with `veri test`; every function with an `ensures` is also called 100 times with generated arguments.

**P5.10 and P5.11, tasks and the explorer** (decisions 175 to 183): `scope:` and `spawn:`, `Shared[T]` cells and locks, with lock misuse trapping in every backend. `veri check --explore` runs the tasks in every order with up to two changes from the default and reports a lost update, a deadlock or an order-dependent result, with the order that causes it. Later, `Channel[T]` (decision 196) carries values, arrays included, from tasks back to the code that ran them. Lock levels (decision 197) came later too: `Lock[n]` locks are taken in increasing order of level, checked at compile time through calls. Not done: real threads.

## Phase 6

**P6.1, the view layer** (decisions 184 to 191, 195): `style`, `theme:` and `view` declarations, built by `veri build --target web` into one HTML page: scoped CSS, the program's functions from the JavaScript backend in a browser mode, and a small runtime that redraws after each event and keeps states by place. Each view expression and click handler is an ordinary checked function, pure, with only handlers changing states, so the checker and the JavaScript backend were reused unchanged. The checker enforces WCAG AA contrast, `alt` text on images, labels on inputs and links to views that exist. Pages are tested under Node.js with a stand-in DOM that clicks and types through them; examples/todo.vr is a to-do list. Views in modules came later (decision 203). Not done: a differential test of views against the interpreter, and a check in a real browser (headless browsers do not run in this environment).

**P6.2, proof export** to Lean, Rocq and Isabelle is not started: none of them is installed here, so exported proofs could not be checked.

**Smaller additions after P6.1.** `random(lo, hi)` and `now()` (decision 198) with the effects `rand` and `clock`: one seeded generator gives the same numbers in every backend, tests fix the seed and clock, and traces keep both, so a replay sees the same draws. `s.byte(i)` (decision 200) reads a string's bytes, with a bounds check the prover models. `veri grammar --json-schema` (decision 199) describes the syntax trees of `veri ast --json`, so a model can be held to well-formed trees as well as to the GBNF.

**The standard library** (decisions 201 and 202) is written in Veri and built into the compiler: `std.math` (proved completely), `std.text` (find, split, trim, replace, ...) and `std.collections` (`Map`, `Set`). Each module is held to the rules of any program file by the compiler's own tests: format, grammar, no anti-slop warning, examples and property tests, and proof. Those tests found a weak spec on the first run (`sign`'s `ensures` could overflow). Not done: hashed maps, file and network access (they need platform effects), and text case and parsing beyond `to_i64`.

**Trust and determinism** (decisions 203 to 205). Views and styles can live in modules (`pub view`, used as `parts.Counter(...)`). The prover now limits each Z3 check by Z3's deterministic work count instead of a time limit, so the same goals are decided on any machine. `unsafe:` blocks, which must start with `trusted ensures` lines, let code the solver cannot follow sit inside proved code: the prover assumes the lines, every run still checks them and the block's own runtime checks, and `veri trust` lists each block. Not done: imported theorems and foreign functions in the trust report, and `veri trust --diff`.
