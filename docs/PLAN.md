# Plan

## Phase 1 milestones

Do these in order. After each one: run all tests, commit, tick it here, and update "Current status" in CLAUDE.md.

- [x] **M0:** workspace, crates, docs, and an empty test run that passes.
- [x] **M1:** lexer with indentation, parser, and formatter. `veri tokens`, `veri ast` and `veri fmt` work, with golden tests for valid syntax and syntax errors.
- [x] **M2:** checker: names, types, mutability, exhaustive `match`, distinct types, no implicit conversions, must-use results, and the one-way rules, each with clear errors.
- [x] **M3:** interpreter with runtime checks for contracts, overflow, bounds and division by zero.
- [x] **M4:** C backend, `veri build --target c`, and the differential test between the two backends.
- [x] **M5:** hardening: better error messages, examples (`clamp`, `max_of`, `fib`, a struct, a sum type with `match`, a distinct type), a full README, and a final report.

### Done when

All milestones are ticked, `cargo test` passes, and every file in examples/ gives the same output with `veri run` and with `veri build --target c`. Finish with a short report: what works, what doesn't, and the three best next steps toward phase 2.

## Completing the core (before phase 2)

The gaps listed in docs/REPORT.md, filled in before proving starts. Ownership, effects, refinement types and traits stay in phase 3, as planned below.

- [x] **M6:** growable arrays (`push`, `pop`, slices `xs[a..b]`), `Str` length, slices and `Str.join`, structural `==` on every type, `x is Variant`, `implies` in contracts, parser error recovery (several syntax errors per run), formatter line breaking for long conditions and headers, exact float printing in C.
- [x] **M7:** methods (`impl Type:` with `self`, and `Type.function()`), generic functions and generic types with square brackets.
- [x] **M8:** multi-file programs: `module`, `use`, `pub`.

## Phase 2 milestones

- [x] **P2.1:** `veri prove`: verification conditions from the typed AST, sent to Z3 as SMT-LIB, for `requires`, `ensures`, loop invariants, `decreases`, `assert`, overflow, division and bounds. Unproved goals are diagnostics with counterexamples.
- [x] **P2.2:** proved checks are dropped from the C output; failing inputs are saved as tests.
- [x] **P2.3:** `veri explain` and the spec strength check.

## Phase 3 milestones

The safety features of docs/SPEC.md that the phase 1 language can carry, smallest first:

- [x] **P3.1, effects:** `fn f() ! io:`; a function without `!` is pure. `print` is `io`. Effects are inferred inside a module and must be written on `pub fn`; calling an effectful function from a pure one, or from a contract, is an error.
- [x] **P3.2, refinement types:** `type Percent = i64 where self <= 100`. The fact is checked wherever a value is made (a runtime check that `veri prove` proves and `--proved` erases) and known wherever one is used.
- [x] **P3.3, traits:** `trait Name:` with method signatures and `law`s, `impl Trait for Type:`, bounds on generics (`fn max[T: Ord]`), monomorphized like the rest; `veri prove` proves each law for each impl.
- [x] **P3.4, ownership and borrows:** arrays and values holding them move on assignment and when passed; using a moved value is an error; `xs.clone()` copies; `&x` and `&mut x` borrows in calls (never stored), `&mut self` methods; only one `&mut` at a time.
- [x] **P3.5, units of measure:** `f64[m]`, `i64[cents]`, `f64[m/s^2]`; SI base units built in, others declared with `type usd = unit`. `+`, `-` and comparisons need equal units, `*` and `/` combine them; a literal takes the unit it is expected to have. `f64[m](x)` attaches a unit, `d.raw` removes it. Units are erased after checking.
- [x] **P3.6, checked floats:** `==` and `!=` on floats are compile errors; `a.near(b, tolerance)` compares.
- [x] **P3.7, state types:** `type Conn[S: Closed or Open]:`; `Conn[Open]` and `Conn[Closed]` are different types with one layout, so with ownership an operation on a closed value does not compile.
- [x] **P3.8, linear types:** `@linear type Tx:` values must be consumed exactly once (moved into a call or taken apart); dropping one is an error. `@must_use` types join `Option` and `Result`.
- [x] **P3.9, secret values:** `Secret[T]` cannot reach a branch condition, an index, a loop bound or `print`; `a.ct_eq(b)` compares in constant time.
- [x] **P3.1b, `rand` and `clock`** (added later): `random(lo, hi)` and `now()`, with the effects `rand` and `clock`. One seeded generator (splitmix64) in every backend, `VERI_SEED` and `VERI_CLOCK` for a fixed seed and a fake clock, fixed in tests; traces keep the seed and clock readings.
- [x] **P3.10, resource contracts:** `ensures alloc 0` (checked: no allocation in the function or its callees) and `ensures steps <= e` (loop iterations and calls, proved by `veri prove`).
- [x] **P3.11, proof levels:** `@level sketch|checked|proved` on a module's first line; `proved` modules must prove completely, and calls go only to the same level or higher.
- [x] **P3.12, untrusted input:** `read_line()` gives `Option[Untrusted[Str]]`; untrusted text reaches the safe string types (`Html`, `Sql`, `ShellArg`, `SafePath`) only through `Html.escape`, `Sql.quote`, `ShellArg.quote` and `SafePath.check`, and numbers through `.to_i64()`.

## Phase 4 milestones

- [x] **P4.1, WebAssembly:** `veri build --target wasm file.vr` writes `file.wasm` and a Node.js runner `file.wasm.mjs`; every golden program and example prints the same as in the interpreter, with and without `--proved`.
- [x] **P4.2, JavaScript:** `veri build --target js file.vr` writes one ES2022 module `file.mjs`; `i64` is `BigInt`. Every golden program and example prints the same as in the interpreter, with and without `--proved`. Then `i64` as `Number` where proved to fit in 53 bits: in a `--proved` build, a function over `i64` and `bool` with no calls, arrays or text whose body the prover shows keeps every value within ±(2^53 - 1) gets a copy on numbers, taken when the arguments fit (crates/veri-codegen-js src/numbers.rs, `veri_prove::fits_numbers`); a loop of such arithmetic runs about seven times faster.
- [x] **P4.3, native code:** `veri build --target native file.vr` compiles the WebAssembly module ahead of time to AArch64 assembly (`file.s`) and links it with a small C host into the executable `file`, on arm64 macOS and Linux. Every golden program and example prints the same as in the interpreter, with and without `--proved`. x86-64 too (`--arch x86-64`; on an arm64 Mac it runs under Rosetta, which the tests use). LLVM too (`--target llvm`: LLVM's language as text, which clang optimizes and links, so no crate is needed); about as fast as the C build. Later: Cranelift (debug) once that crate is allowed.

## Phase 5 milestones

The concurrency explorer waits for tasks; the rest of the AI tooling comes first, then packages.

- [x] **P5.1, `veri context`:** `veri context file.vr [symbol]` prints the specs a task needs without function bodies: the whole file, or a function, type or `Type.method` with the functions it calls and the types and traits they mention.
- [x] **P5.2, `veri diff`:** `veri diff old.vr new.vr` reports spec changes apart from code changes, marks an `ensures` that got weaker or a `requires` that got stronger (decided by Z3), and names the smallest allowed version bump.
- [x] **P5.3, `veri grammar`:** the grammar of canonical Veri as GBNF for constrained decoding (`veri grammar`), and `veri grammar --check file.vr`. The syntax tree as JSON (`veri ast --json`) and back (`veri fmt --from-json`) came later, then its JSON Schema (`veri grammar --json-schema`). The names in scope at a cursor came later (`veri names file.vr LINE:COLUMN [--json]`, from the checker itself, in Rust and in the driver in Veri), for type-aware decoding.
- [x] **P5.4, anti-slop rules:** unused variables, parameters, imports and private functions; stubs (empty bodies); filler comments. Errors at `checked` and `proved`, warnings at `sketch`. `ensures` or `examples` on every `pub fn` came with P5.8, and `todo()` (code not written yet: traps when reached, unproved for `veri prove`, a warning only at `sketch`), copied function bodies (V0155) and one-use wrappers (V0156) later.
- [x] **P5.5, record and replay:** `veri run --record trace` saves the input a run read and what it printed; `veri replay trace` reruns it and reports the first difference.
- [x] **P5.6, packages and effect permissions:** `veri.toml` next to the main file names the package and its dependencies (folders with their own `veri.toml`); `use log.fmt` reads `fmt.vr` from dependency `log`; a package uses only its own modules and its dependencies; each dependency may use only the effects its user's manifest lists, and `veri approve log io` allows one more.
- [x] **P5.7, `veri publish`:** compare the package's public specs with its last release (`.veri/release/`) as `veri diff` does; a `veri.toml` still at the released version gets the smallest allowed bump, and a version smaller than the specs require is refused.
- [x] **P5.8, examples and tests:** `examples:` after a function's contracts (one `bool` expression per line) and top-level `test "name":` blocks, run by `veri test` in the interpreter, never compiled or proved; `veri explain` and `veri context` show examples. With them, the anti-slop rule that every `pub fn` without effects has `ensures` or `examples:`.
- [x] **P5.9, property tests:** `veri test` calls each function with an `ensures` 100 times with generated arguments (from a fixed seed, extremes included), skips those its `requires` turns away, and reports the first call that traps.
- [x] **`veri new`:** a package folder with a manifest and a `main.vr` that checks, runs, passes `veri test` and publishes.
- [x] **P5.10, tasks:** `scope:` and `spawn:` (only directly inside a `scope:`), `Shared[T]` cells and `Lock`s, the effect `task`. A task reads the variables around it and changes none; every backend runs a task to completion where it is spawned. Lock misuse traps; the prover reports lock checks as not decided. `Channel[T]` (`send`, `receive`) and lock levels (`Lock[n]`, taken in increasing order, checked at compile time) came later. Real threads too, in C builds: `veri build --target c --threads` runs each task on a thread of its own while there are processors for it (inline otherwise), with cells, locks and channels behind one mutex, a waiting `acquire`, and a deadlock reported when every task waits; a program `check --explore` finds no difference in prints the same (tested on every golden program and example with tasks).
- [x] **P5.11, concurrency explorer:** `veri check --explore [--tasks N] [--steps N]` runs the tasks in every order with up to two changes from the default order (among the first N tasks and steps) and reports a deadlock, a trap or an output that depends on the order, with the order that causes it.

## Phase 6 milestones

- [x] **P6.1, the view layer:** `style` declarations (typed properties, written-out values, WCAG AA contrast) and `view` declarations (`state`, `text`, `button ... on click:`, `input ... bind:`, `image ... alt:`, `link ... to:`, `column`, `row`, `if`, `for`, other views), checked like any code and pure; `veri build --target web` writes one HTML page with scoped CSS, the program's functions as JavaScript and a small view runtime. A `theme:` of named values for styles came later, then views in modules, then a differential test of views against the interpreter (veri-interp src/page.rs draws and clicks through each page as the browser runtime does; `views_agree_with_pages`).
- [x] **P6.3, standard library** (done before P6.2): `std.math` (proved) and `std.text`, written in Veri and built into the compiler, loaded with `use std.NAME`. Then `std.collections` (`Map`, `Set`, as lists searched with `==`). Later: hashed maps, more of `text` (case, parsing), `io` and `fs` with platform effects.
- [x] **P6.2, proof export:** `veri export --lean` (crates/veri-export) writes the pure functions over integers and booleans as Lean 4 definitions, loops as recursive helpers with invariant lemmas, and each `ensures` as a theorem with a fixed tactic proof; Lean re-checks it, and refused proofs become `sorry`. `@level certified` needs every pure function exported and re-checked. The driver in Veri exports the same file (selfhost/export, driver/exporting.vr). Recursive functions with `decreases` are exported too (definitions by well-founded recursion, theorems by functional induction). Structs of integers and booleans are exported too (Lean structures with `DecidableEq`; a changed field is a copy `{ s with f := v }`; theorems take struct parameters apart with `cases`). Later: arrays, sum types, and validating the generated code. Rocq and Isabelle are left out for now: neither is installed here to check against (see DECISIONS).

## Long-term plan

docs/SPEC.md's "Build roadmap" is the full plan. Phase 1 above is a cut-down first step of its roadmap phase 1. After phase 1:

- [x] **Phase 2, proving:** connect Z3 so `requires`, `ensures` and loop invariants are proved before the program runs, and drop runtime checks that are proved. Add the spec strength check, `veri explain`, and failing inputs saved as tests.
- [x] **Phase 3, safety:** ownership, borrows, effects, refinement types, units of measure, state types, linear types, `Secret[T]`, `Untrusted[T]`, resource contracts, and the proof levels from `sketch` to `proved`.
- [x] **Phase 4, more targets:** WebAssembly, then JavaScript, then native code with Cranelift (debug) and LLVM (release).
- [x] **Phase 5, AI and package tooling:** `veri context`, `veri diff`, anti-slop rules, grammar export, effect permissions, automatic version numbers, record and replay, and the concurrency explorer.
- [x] **Phase 6, web and certified:** the `view` layer for HTML/CSS, and proof export to Lean (Rocq and Isabelle later).
- [x] **Phase 7, self-hosting:** rewrite the compiler in Veri itself. The Rust compiler then becomes the bootstrap. Each stage is rewritten in selfhost/ and must give exactly the output of its Rust stage on every file in the repository.
  - [x] **P7.1, lexer:** selfhost/lexer.vr prints what `veri tokens` prints (crates/veri-cli/tests/selfhost.rs, built with the C backend).
  - [x] **P7.2, parser:** selfhost/parser.vr prints what `veri ast` prints (modules in selfhost/syntax: lex, tree, parse, types, code, views, items).
  - [x] **P7.3, formatter:** selfhost/formatter.vr prints what `veri fmt` writes, also for each file without blank lines and with doubled line breaks (modules in selfhost/fmt: out, exprs, wrap, blocks, views, layout).
  - [x] **P7.4, checker (core):** selfhost/checker.vr prints veri-check's first diagnostic (code and span) or `ok` on every file in the core of the language, and `outside:` for the rest (modules in selfhost/check: ty, state, decls, rules, code, effects, owner, subset). The parser records spans, checked against `veri ast --spans`.
  - [x] **P7.5:** the checker beyond the core (methods, `@level`, `examples:`, `unsafe:` blocks, `random`, `now`, refinement types, modules, untrusted input, generic types and functions, template macros, secrets, traits, `@linear`/`@must_use`, state types, units of measure, `test` blocks, resource contracts, tasks, lock levels, safe text types, views and code macros, run in the interpreter in Veri).
  - [x] **P7.6, backend:** selfhost/compiler.vr writes C for every program the checker in Veri covers (79 of the run tests and examples), run against the interpreter (modules in selfhost/emit). It grows with P7.5.
  - [x] **P7.7, bootstrap:** the compiler in Veri compiles itself: the build of selfhost/compiler.vr by the Rust compiler writes C for its own source, the compiler built from that C writes the same C again, and the checker it builds agrees with veri-check (crates/veri-cli/tests/bootstrap.rs).
  - [x] **P7.8, files and programs:** what a toolchain written in Veri needs from outside: `program_args()` (effect `io`), `read_file` and `write_file` (effect `fs`), `run_program` with the built-in `Exit` struct (effect `proc`), in every backend, the prover, and the checker and compiler in Veri (veri-ast tast/system.rs, veri-check src/system.rs, C runtime_system.c, the shared node host, wasm imports and the native host; selfhost check/system.vr, emit/system.vr).
  - [x] **P7.9, the whole toolchain in Veri:** (done: selfhost/veri.vr runs `tokens`, `ast`, `fmt`, `check`, `run` (an interpreter in Veri, selfhost/run), `test` and `build` on files, loads modules and the standard library itself, and builds itself to a fixed point; crates/veri-cli/tests/driver.rs; every command is now in the driver, `ast --json`, `fmt --from-json`, `check --json` with Rust's messages and hints, diagnostics in text drawn as Rust's renderer draws them, and syntax errors reported as veri-parser reports them, going on after each) every command of `veri`, written in Veri and compared with its Rust stage: the interpreter (`run`, `test`), the prover (`prove`, `--strength`), the other backends (WebAssembly, JavaScript, native, web), and the tools (`explain`, `context`, `diff`, `grammar`, `trust`, record and replay, `publish`, the explorer, the anti-slop rules). Then `veri` itself is a Veri program, and the Rust compiler only starts it: with `VERI_DRIVER=veri` the Rust `veri` builds the driver once, caches it and hands it every command (veri-cli src/launch.rs).
- [x] **Phase 8, macros:** code that writes code, expanded on the syntax tree before checking, so every expansion is checked, formatted and proved like hand-written code and its errors point at the call.
  - [x] **P8.1, template macros** (what C's `#define` and Rust's `macro_rules!` are used for): `macro name(a, b) = expression` and `macro name(a, b):` with a block, used as `name!(x, y)`; `pub macro` and `alias.name!(x)` across modules. crates/veri-macro expands them between parsing and checking; `veri expand` prints the result. Arguments are syntax trees, not text, so there are no precedence surprises (an argument used twice runs twice, as in Rust); names a macro declares are renamed in each copy, so they cannot capture the caller's; expanded code has the call's span. Codes V0159 (unknown macro), V0160 (wrong use: argument count, a block macro as a value, expansion more than 32 deep). The checker and compiler in Veri expand them too (selfhost/check/expand.vr), with the same errors.
  - [x] **P8.2, code macros** (Lisp's `defmacro`, Rust's procedural macros): `macro fn name(a: Str) -> Str:`, an ordinary Veri function the compiler runs at compile time (in the interpreter, at most `STEPS` = 1,000,000 steps) on the source text of a call's arguments; the text it gives is parsed (one expression where a value is wanted, statements on a line of their own) and copied in like a template macro's body. A file's `macro fn`s are checked together with the standard library modules it uses, so they call each other and `std.text`; those with other types are helpers. Their `examples:` run when they are checked. Errors: the macro's own check errors, and V0160 for a run that traps or does not finish, text that does not parse, statements where a value is wanted, and a `!` call of a helper.
  - [x] **P8.3, syntax values for code macros**: `Syntax` (built-in struct `kind`, `text`, `kids`: the parser's tree as `veri ast` prints it) and `quote:` with `{x}` to build trees, so code macros need not print and re-parse text. A `macro fn` may take and give `Syntax` instead of `Str`; a tree it gives is written out as code (veri-ast src/unparse.rs) and parsed as text is. veri-macro src/quote.rs replaces each `quote:` by `Syntax(...)` values before checking; the Veri stages do the same (check/quotes.vr, check/unparse.vr). Errors: V0010 for `{x}` outside `quote:` and a `quote:` inside another, V0015 for `quote:` on a header line, V0160 for a tree that is not code.
