# Veri: project notes

Veri is a systems language with Python-style syntax, Rust-style safety, built-in contracts and proofs, and compilers to C first, then WebAssembly, JavaScript, HTML/CSS and native code. It is designed for AI to write: short syntax, exactly one way to write each thing (like Go), one canonical format, and errors as structured data.

This repo is the phase 1 compiler in Rust: the smallest working core, built so that changing it later is cheap.

Work on your own. When something is unclear, make a reasonable choice and record it in docs/DECISIONS.md. Do not stop to ask, unless `cargo` or `cc` is missing.

## Docs

- docs/SPEC.md: the full language specification (the long-term design).
- docs/PHASE1.md: the language subset and scope for phase 1. Read this before changing the compiler.
- docs/PLAN.md: milestones (tick them as they finish) and the long-term plan.
- docs/DECISIONS.md: every design decision with its reason. Add to it.
- docs/ITERATING.md: the checklist for adding or changing a language feature.

## Commands

Each takes one `.vr` file.

```
veri tokens file.vr            token stream with INDENT/DEDENT
veri ast file.vr [--json|--spans]  parsed AST (--json: nested JSON, read back by fmt --from-json; --spans: each node's span)
veri fmt file.vr               rewrite into canonical layout (--check: only report)
veri fmt --from-json tree.json write tree.vr from a JSON syntax tree
veri expand file.vr            the file with its macro calls expanded
veri check file.vr [--json]    syntax, format, names, types, one-way rules
veri run file.vr               check, then interpret
veri build --target c file.vr  check, then emit file.c and compile it with cc
veri prove file.vr [--json] [--save]   prove with Z3 that no runtime check can fail
veri test file.vr              run examples, test blocks and property tests, then the calls saved in tests/found/
veri explain file.vr           every contract in plain English
veri trust file.vr [--json]    every `unsafe:` block and what the prover assumes for it
veri context file.vr [symbol]  the specs a task needs, without bodies
veri diff old.vr new.vr        spec changes apart from code changes, and the version bump
veri grammar [--gbnf]          the grammar as GBNF (--check file.vr: where a file leaves it)
veri grammar --json-schema     the JSON Schema of syntax trees (ast --json, fmt --from-json)
veri run --record t file.vr    run, saving input and output to the trace t
veri replay t                  rerun the program of trace t on its input; report the first difference
veri approve dep effect        allow dependency dep the effect in ./veri.toml
veri new folder                create a package: veri.toml and a main.vr that passes its tests
veri publish folder            release a package: pick or check the version bump from its specs
veri check --strength file.vr  mutate proved code; report changes the specs allow
veri check --explore file.vr   run tasks in many orders; report one that changes the result
veri build --target c --proved file.vr  leave proved checks out of the C
veri build --target wasm file.vr        write file.wasm and file.wasm.mjs; run with node file.wasm.mjs
veri build --target js file.vr          write file.mjs; run with node file.mjs
veri build --target web file.vr         write file.html from the views (view App first)
veri build --target native file.vr      write file.s (AArch64) and link it into file
```

Development:

```
cargo test
cargo clippy --all-targets -- -D warnings
cargo insta review             accept intended golden changes, then read the git diff
```

## Code layout

```
Cargo.toml                 workspace
crates/veri-diagnostics/   Diagnostic struct, text and JSON rendering
crates/veri-lexer/         tokens, indentation into INDENT/DEDENT
crates/veri-ast/           parsed AST and typed AST, arenas, IDs, spans
crates/veri-parser/        recursive-descent parser
crates/veri-macro/         macro expansion between parsing and checking
crates/veri-fmt/           canonical formatter
crates/veri-check/         names, types, mutability, match coverage, one-way rules
crates/veri-interp/        tree-walking interpreter with runtime checks
crates/veri-codegen-c/     C11 code generation
crates/veri-codegen-wasm/  WebAssembly code generation (own encoder) and the Node.js runner
crates/veri-codegen-js/    JavaScript code generation, and the host (host.js) both node targets share
crates/veri-codegen-web/   the web target: one HTML page from views and styles, the view runtime
crates/veri-codegen-native/ AArch64 code from the WebAssembly module, and the C host (host.c)
crates/veri-prove/         symbolic executor and Z3 (SMT-LIB) prover, spec strength check
crates/veri-explain/       contracts as English sentences
crates/veri-context/       spec headers for `veri context`
crates/veri-diff/          spec comparison for `veri diff`
crates/veri-grammar/       the GBNF grammar and an Earley recognizer to test it
crates/veri-slop/          anti-slop rules: unused names, stubs, filler comments
crates/veri-std/           the standard library, in Veri (std/*.vr), embedded in the compiler
crates/veri-cli/           the `veri` binary, plus golden and differential tests
selfhost/                  phase 7: the compiler's stages rewritten in Veri
tests/golden/              name.vr with snapshots of output or errors
examples/                  small .vr programs
docs/                      SPEC.md, PHASE1.md, PLAN.md, DECISIONS.md, ITERATING.md
```

Fixed choices (reasons in docs/DECISIONS.md): Rust 2024 edition; hand-written lexer and recursive-descent parser; AST and typed AST in arenas addressed by typed IDs, every node with a span, no `Rc`/`RefCell` trees; allowed crates are ariadne, serde, serde_json, insta (record any other); the C backend may leak array memory for now.

## Rules for keeping the code easy to change

- One crate per stage. Each stage is a plain function from input to output, with no global state.
- Diagnostics are one struct: a stable code (V0001, V0002, ...), message, source span and optional hint. They render as readable text, or as JSON with `--json`.
- A feature counts as done only when it has a golden test and an example.
- Golden tests use insta. Accept intentional changes with `cargo insta review`, then check the diff in git.
- Differential testing: every golden program runs through both the interpreter and the compiled C. The outputs must match exactly.
- Formatter tests: formatting any file twice gives the same result as once, and every file in examples/ is already formatted.
- Every ruled-out form (`while`, a final `return`, `+` on strings, implicit conversions, ignored results, `_` on own sum types) has a golden error test.
- Keep files under about 400 lines. Split them when they grow. Prefer plain, readable code over clever code.
- `cargo test` and `cargo clippy -- -D warnings` must pass before every commit.
- Small commits: one per feature, with a message that says what and why.

## One way to write it (phase 1, enforced)

- `for` is the only loop: `for:` (forever), `for cond:`, `for x in xs:`, `for i in 0..n:`. There is no `while`.
- `if` / `elif` / `else` is the only conditional, and it is an expression.
- A block's last expression is its value. `return` is only for leaving early. `return x` as the last line of a block is an error whose hint says to remove `return`.
- `+` on `Str` is a type error. Build strings with interpolation.
- Structs and variants are created with named fields only.
- Errors are reported with `Result` values, never exceptions or sentinel values.
- `veri fmt` prints the only accepted layout and has no options. It also rewrites `x = x + e` to `x += e` and removes a final `return`. `veri check` fails on any file that is not formatted, with a hint to run `veri fmt`.

Type safety: distinct types never mix with their base; no implicit numeric conversions (`i64(x)` only when lossless, `x.try_into[i32]()` returns `Option`); an ignored `Option`/`Result` statement is an error; overflow, division by zero and out-of-bounds indexing trap with a clear message.

## Current status

- M0 done: workspace, nine crates, diagnostics (Span, Diagnostic, stable codes in `veri-diagnostics/src/codes.rs`, text and JSON rendering).
- M1 done: lexer (INDENT/DEDENT, comments kept, string interpolation), parser (stops at first error), formatter (canonical layout plus rewrites), `veri tokens`, `veri ast`, `veri fmt [--check]`. Golden tests in tests/golden/{tokens,syntax}; snapshots in crates/veri-cli/tests/snapshots.
- M2 done: checker (crates/veri-check) builds the typed AST (veri-ast/src/tast.rs): names, types, mutability, exhaustive match, distinct types, no implicit conversions (literals default to i64), must-use, one-way rules. `veri check [--json]` also rejects unformatted files. Golden tests in tests/golden/check.
- M3 done: tree-walking interpreter (crates/veri-interp) with traps for overflow, division by zero, bounds, contracts and call depth; `veri run`. Golden run tests in tests/golden/run (trap_*.vr are the runtime errors).
- M4 done: C backend (crates/veri-codegen-c, runtime in src/runtime.c), `veri build --target c`. crates/veri-cli/tests/differential.rs runs every program in tests/golden/run and examples/ through both backends and requires identical stdout, stderr and exit code.
- M5 done: examples/ (clamp, max_of, fib, gcd, point, shapes, user_id), hints for habits from other languages, long-list wrapping in the formatter, full README, and docs/REPORT.md (what works, what doesn't, next steps).
- Phase 1 is complete. docs/PLAN.md now lists M6–M8 (completing the core) and P2.1–P2.3 (phase 2).
- M6 done: push/pop, slices, Str len/slices/Str.join, structural ==, `is`, `implies`, parser error recovery, formatter breaks long conditions and headers, exact float printing in C.
- M7 done: `impl Type:` blocks with `self` methods and `Type.f()` associated functions; generic functions and types (`fn f[T]`, `type Pair[A, B]`), monomorphized in the checker (crates/veri-check/src/generics.rs, methods.rs): templates checked once with `Ty::Param`, concrete copies made on use and checked in `check_instances`; type arguments inferred from arguments and the expected type. Backends unchanged except name cleaning (`fn_c_name`, `type_ident`) and skipping `TProgram.open_types`.
- M8 done: `module a.b` / `use a.b` / `pub`. The CLI loader (crates/veri-cli/src/load.rs) reads `a/b.vr` next to the main file and gives each file a base offset (`SourceFile.base`, `Sources`), so spans are global; the checker (`check_modules`, src/modules.rs) keys every item by qualified name and switches `ast`/`src` per module.
- P2.1 done: `veri prove file.vr [--json]` (crates/veri-prove) proves with Z3 (`z3 -in` subprocess, SMT-LIB) that no runtime check can fail; unproved goals are V0300 with counterexamples, undecided ones V0301. Symbolic execution over the typed AST: exec.rs (state, goals), exprs.rs, control.rs, loops.rs (invariant cuts), calls.rs (modular, small helpers run in place), heap.rs (arrays as heap references, frame rules), values.rs (counterexamples as Veri values). Golden tests in tests/golden/prove (each failing test has one possible counterexample); `VERI_SMT_LOG=file` saves the solver conversation.
- P2.2 done: `Check` (veri-ast tast.rs) names each runtime check; `veri_prove::proved_checks` + `veri_codegen_c::generate_proved` (src/erase.rs) leave proved checks out with `build --proved`; the differential test also runs `--proved` builds. Counterexamples become calls (`values.rs` `call_text`) replayed in the interpreter with a step budget (veri-cli src/replay.rs, `veri_interp::run_limited`); `prove --save` writes confirmed ones to tests/found/<file>/*.found, `veri test` reruns them (src/proving.rs).
- P2.3 done: `veri explain` (crates/veri-explain, templates over the typed AST) and `veri check --strength` (veri-prove src/strength.rs: mutate bodies of proved functions with an `ensures`, re-prove that function only; survivors are V0302; NAME.strength lists reviewed equivalent changes). Golden tests in tests/golden/{explain,strength}. Phase 2 is complete.
- P3.1 done: effects `io` and `diverge` (veri-check src/effects.rs, run after type checking): inferred for every function into `TFn.effects`; a `pub fn` lists exactly its effects after `!`, private ones write none; contracts call only pure functions. Codes V0129–V0133.
- P3.2 done: refinement types `type Percent = i64 where 0 <= self <= 100` (veri-check src/refine.rs): a `TypeDef::Distinct` with `refine: Some(Refinement { pred, text })`, the predicate a function `Percent.where`. The checker inserts `Refine` (checked) where a base value meets an expected refinement type (`coerce`) and `Unwrap` on every read (`expr_mode`); op-assignments to refined places check in each backend. The prover assumes predicates in `typed()` and proves `Check::Refine` goals.
- P3.3 done: traits (veri-check src/traits.rs, laws.rs; parser src/traits.rs): `trait` with signatures over `Self` and `law`s, `impl Trait for Type:` checked against the trait, bounds `[T: Trait]` on functions (`FnSource.bounds`), checked when a copy is made. Calls on a bounded `T` are typed from the trait in the template and are plain method calls in copies. Laws become functions in `TProgram.laws`, proved by `veri prove`, skipped by the C backend.
- P3.4 done: ownership and borrows (veri-check src/ownership.rs and ownership/places.rs for moves and exclusivity; src/borrows.rs for `&`/`&mut` arguments and `.clone()`). `TFn.modes: Vec<ParamMode>` gives each parameter Owned, Shared (`&T`, and `self`) or Mut (`&mut T`, `&mut self`). A value holding an array moves; V0135 is use after move, V0136 a bad borrow. `&mut` is copy-in/copy-out: the interpreter writes back (`lent_back`), C passes `T*`, and the prover writes back the final or a fresh value. `TExprKind::Clone` is a deep copy (C `vclone_T` in codegen src/clone.rs). The prover assumes parameters' arrays are distinct. Found calls may have setup lines (`var n = 5` then `bump(&mut n)`).
- P3.5 done: units of measure (veri-check src/units.rs; parser src/units.rs). `Ty::Measure(base, units)` exists only in the checker: `erase_units` replaces it with the base before returning. AST `TypeExprKind::Measure`, `ExprKind::Measure` (`f64[m](x)`), `ItemKind::Unit` (`type usd = unit`), `UnitExpr::canonical()`. Token `Caret` only in units.
- P3.6 done: checked floats (veri-check src/floats.rs): `==`/`!=` on types holding f64 is V0137; `TExprKind::Near(a, b, tol)` for `a.near(b, tol)`.
- P3.7 done: state types (veri-check src/states.rs): `ItemKind::Struct.states`, `Ty::State`, `Checker.state_params`; copies of state types are in `TProgram.moves` (values move although they hold no array).
- P3.8 done: linear and must-use types (`Item.attrs`; veri-check src/linear.rs and ownership/linear.rs): `TProgram.linear`/`must_use`; live linear locals tracked in the ownership state; V0138.
- P3.9 done: secret values (veri-check src/secrets.rs): `Ty::Secret` erased with units in `erase_units`; `TExprKind::CtEq` (C `veri_ct_eq`); written types of secret params/fields in `TProgram.written_params`/`written_fields` for counterexamples; V0139.
- P3.10 done: resource contracts (veri-check src/resources.rs): `ContractKind::Alloc`/`TFn.no_alloc` checked over the call graph; `TExprKind::Steps` counted by interp (`done`, `starts`, `spec`) and C (`veri_steps`, `veri_spec`), prover `State.steps`/`steps_base`/`spec_exec`; V0140.
- P3.11 done: proof levels (veri-check src/levels.rs; `ItemKind::Level`, `TFn.level`, `Level` in tast). The CLI skips the format check for `sketch` files; `compile_c` proves programs with `proved` code (`proving::require_proved`, `proved_at_level`). Golden build tests in tests/golden/build. V0141.
- P3.12 done: untrusted input (veri-check src/untrusted.rs): `TExprKind::ReadLine`, `TExprKind::Text(TextOp, _)` (tast/text.rs; interp src/text.rs; C runtime src/runtime_text.c); `Ty::Untrusted` erased like `Secret`; safe types are distinct types made by `safe_type`. Tests feed `NAME.in` as input (`veri_cli::run_input`). Phase 3 is complete.
- P4.1 done: WebAssembly (crates/veri-codegen-wasm): encode.rs (binary format), layout.rs (values in linear memory: boxes with 8-byte slots, copy on write in places.rs), runtime/ (helpers in WebAssembly), func.rs (per-function state, labels), runner.mjs (Node.js host: output, input, traps, float formatting; runs the module in a worker thread for stack depth). `veri_cli::compile_wasm`; the differential test also compares wasm (skipped without `node`); golden tests in tests/golden/wasm. `erasable` now lives in veri-ast src/erase.rs.
- P4.2 done: JavaScript (crates/veri-codegen-js), one ES module per program, structured like the C backend (wrapper and body per function, a temporary per trapping step): exprs.rs, stmts.rs, values.rs, places.rs (copy on write of struct arrays, `&mut` as `[container, key]` references). src/host.js (output, input, traps, float formatting, text from outside, worker start) is shared with the wasm runner (`veri_codegen_js::HOST`); src/runtime.js mirrors runtime.c. i64 is BigInt. The wasm runner is now NAME.wasm.mjs; the differential and golden tests (tests/golden/js) cover both node targets.
- P4.3 done: native code (crates/veri-codegen-native): `veri_codegen_wasm::module` gives the module before encoding; decode.rs reads its function bodies, func.rs and num.rs translate each to AArch64 (operand stack in fixed frame slots, x28 memory base, x27 globals, x0 points at arguments), lib.rs adds the C entry stubs and data. host.c (appended to the C runtime, given to `cc` on stdin) owns linear memory (a 8 GiB mmap reservation) and implements the imports. Only arm64 macOS and Linux (`Os::host`); tests skip elsewhere. Golden tests in tests/golden/native. Phase 4 is complete.
- P5.1 done: `veri context` (crates/veri-context): lib.rs picks declarations (`Pick::Whole`, `Pick::Method`) by the identifiers their source text uses (lexed, interpolations included): called functions as headers, types and traits transitively, a type's `impl`s; headers.rs clones the AST, keeps only the top contracts of each body and prints with veri-fmt. Works on parsed files (veri-cli src/context.rs). Golden tests in tests/golden/context (`# context: SYMBOL` lines name the symbols). Target golden tests moved to crates/veri-cli/tests/targets.rs.
- P5.2 done: `veri diff old.vr new.vr` (crates/veri-diff): spec.rs reads each declaration's signature, contracts and body text from the AST; ask.rs turns each changed contract into implication questions, small functions `veri_diff_N` with `ensures result` (`self`/`result` renamed to `veri_self`/`veri_result`); lib.rs classifies the answers and picks the version bump. veri-cli src/diff.rs appends the questions to the new file, checks it and proves only them (one at a time if they do not check together). Golden tests in tests/golden/diff (NAME.old.vr, NAME.new.vr; need Z3).
- P5.3 done: `veri grammar` (crates/veri-grammar): grammar.rs (expressions `E`, `Grammar`, GBNF printer; a round-trip test reads the GBNF back), veri.rs (the grammar: rules per indentation depth up to `MAX_DEPTH` = 8, expressions without precedence in a flat and a nested form), earley.rs (recognizer). tests/files.rs checks that every canonical .vr file in the repo matches. The GBNF is snapshotted (golden__gbnf.snap); tests/golden/grammar has `--check` cases. `--json-schema`: src/schema.rs and schema/code.rs write the schema by hand after the serde layout of the AST; tests/schema.rs validates the tree of every program against it (golden__json_schema.snap).
- P5.4 done: anti-slop rules (crates/veri-slop) on the syntax tree of each file, run by the CLI front end (`frontend_with(file, slop)`) only when everything else passed; walk.rs resolves names by scope (unused locals, parameters, bindings, quantifier variables; loop variables and `impl Trait` parameters exempt), lib.rs finds private functions and methods unreachable from roots (by name), unused `use` lines, empty bodies; comments.rs flags filler comments; shapes.rs copied bodies (V0155) and one-use wrappers (V0156). Codes V0142–V0144. In `sketch` files they are warnings (`Severity::Warning`, shown only by `veri check`). `veri diff` and replay skip them (their programs are generated).
- P5.5 done: `veri run --record trace` and `veri replay trace` (veri-cli src/record.rs): a trace (JSON, `Trace`) holds the input the run read (`Taped` reader), its output (`Tee`), trap message and exit code, and the program path relative to the trace. Replay reports the first difference: output line, error output, exit code, input not read, input asked for past the recording. Golden tests in tests/golden/replay (*.trace); examples/guestbook.trace. Phase 5 milestones P5.1–P5.5 are done.
- P5.6 done: packages (veri-cli src/manifest.rs: the `veri.toml` subset of TOML, `approve`; src/packages.rs: `read_packages` reads the manifests before any module, `Packages::locate` maps a module path to its package and file, `permissions` compares each dependency's effects, by the file each function is in, with its user's manifest). The loader (`Program.packages`, `Program.manifests`) adds the manifests to `Sources` after the modules so errors can point into them. Codes V0145 (effect not allowed), V0146 (bad manifest). Golden tests in tests/golden/package/*/main.vr (shared libraries in package/libs); example in examples/packages.
- P5.7 done: `veri publish <folder>` (veri-cli src/publish.rs): checks every .vr file of the package, compares each with its copy in `.veri/release/` using veri-diff (`veri_diff::compare` returns the bump; questions asked through `diff::ask`), then picks the version (still at the release: bumped automatically; too small: refused) and records the release. Golden tests in tests/golden/publish/NAME/{now,release} (copied to a temporary folder; need Z3), in crates/veri-cli/tests/tooling.rs with the package and replay tests.
- P5.8 done: `examples:` (AST `StmtKind::Examples(BlockId)`, after `requires`/`ensures`) and `test "name":` items (`ItemKind::Test`; `test` was a reserved keyword). The checker (src/testing.rs) makes each example line a function from nothing to `bool` and each test a function to `()` (`TProgram.examples`, `TProgram.tests`); `TProgram::not_compiled()` (laws, examples, tests) is what the backends skip, and the prover and level rules skip `is_test` functions. `veri test` (veri-cli src/testing.rs, `veri_interp::run_nullary`) runs them before the found calls. Anti-slop V0147: a `pub fn` without effects needs `ensures` or `examples:`. Golden tests in tests/golden/test.
- P5.9 done: property tests (veri-interp src/props.rs: `property(prog, sources, f, tries)` generates arguments by type from a seeded xorshift, checks refinements and `requires` with `spec_eval`, calls through `Interp::call`; `Property::{Passed, Failed, Skipped}`), run by `veri test` for each function with an `ensures` in the file given (veri-cli src/testing.rs). Golden test tests/golden/test/properties.vr.
- P5.10 done: tasks (veri-check src/tasks.rs): `StmtKind::Scope`/`Spawn` (contextual words, like `examples`), `TExprKind::{Scope, Spawn, Task(TaskOp, args)}` (tast/task.rs, with the trap messages), `Ty::Shared(T)` (`Lock` is a distinct type over `Shared[bool]`, `Checker::lock_type`), effect `task`, `FnCtx.conc`/`task_start` for the spawn rules. Every backend runs a task inline: interp src/tasks.rs (`held`), C and JS `veri_held`, wasm global `HELD`. Prover src/tasks.rs (cells opaque, lock checks V0301). Codes V0148–V0150.
- P5.11 done: `veri check --explore [--tasks N] [--steps N]` (veri-interp src/explore.rs, src/sched.rs; veri-cli src/explore.rs). Stateless: every order is run from the start; a task is rerun from its start for each step, replaying its logged events (`Interp::event`, `Flow::Yield` at the next one). Events: cell and lock operations, spawn, the end of a non-empty scope, print, read_line; `Shared.new` is a local event (`local_event`). Orders with up to `CHANGES` = 2 changes from the default (newest enabled task), fewest first. Golden tests in tests/golden/explore. Phase 5 is complete.
- P6.1 done: the view layer. AST `ItemKind::Style`/`ItemKind::View` (veri-ast src/view.rs; parser src/views.rs; words contextual, `view` a keyword). The checker (src/styles.rs: written-out values to CSS, contrast V0152; src/views.rs) makes each view expression and click handler a function of the names in scope (params, states, `for` variables; handlers take states `&mut`) into `TProgram.view_fns` (skipped by `not_compiled`, pure: V0153), and `TProgram.styles`/`views` (tast/view.rs `TNode`). `veri_codegen_js::library` emits functions with a browser host; crates/veri-codegen-web writes the page (src/view.js the runtime: full redraw, states keyed by place; `input ... bind:` fields keep focus and caret; one `theme:` (`ItemKind::Theme`) of values styles use as `theme.name`, put in at compile time). Tests: tests/golden/web/NAME.vr with actions in NAME.do, run by src/driver.mjs with a stand-in DOM (targets.rs `web`, `example_pages`). Codes V0151–V0154.
- P7.1 done: selfhost/lexer.vr, the lexer in Veri (source read as `Untrusted[Str]`; `s.byte(i)` now works on untrusted text). crates/veri-cli/tests/selfhost.rs builds it with the C backend and requires output identical to `veri_lexer::dump_tokens` on every lexable .vr file in the repo (tests/golden, examples, selfhost, std), plus three files in the interpreter.
- P7.2 done: selfhost/parser.vr prints what `veri ast` prints; the lexer moved into selfhost/syntax/lex.vr (tokens as `Token` values) and both stages share it. The tree is generic (`tree.Node`: kind, text, children; one node per dump line). Modules: parse (reading position, first error kept, then every token reads as Eof), types (types written out as text, canonical units), code (expressions), stmts (blocks and statements), views, items. The test also builds and compares the parser, and runs each module's examples alone: a main file with `module a.b` now finds other modules from the folder its path implies (`load.rs` `module_depth`).
- P7.3 done: selfhost/formatter.vr prints what `veri fmt` writes (modules in selfhost/fmt: out is the output and column, exprs, wrap, blocks, views, layout). The tree now keeps what layout needs: `Node.blank` (blank line before), `Node.note` (trailing or header comment as printed, or a comment node's own text), `Node.parts` (header pieces: a function's `pub `, name with type parameters, return type, sorted effects, then each parameter; traits' signatures; distinct types; view styles, links and binds); tokens carry `line` and `raw`. The test also runs the formatter on every file with blank lines removed and with line breaks doubled.
- P7.4 done (core): selfhost/checker.vr prints veri-check's first diagnostic as `CODE start..end`, or `ok`, or `outside: FEATURE` beyond the core (check/subset.vr). Modules in selfhost/check: ty (types as text), state (Checker, TNode, Sig, TypeDef), decls, rules (non-recursive checks), code (bodies and statements), exprs, calls, flow (these four use each other), effects, owner, levels. The parser records spans (`Node.start`/`end`, `veri ast --spans` via `dump_ast_spans`) and `info` nodes (names, types, params, patterns). Test: `compiled_checker_matches_on_the_core` (at least 150 files).
- P7.6 done (for the core): selfhost/compiler.vr reads `NAME\nSOURCE`, checks with check/, prints C for the C runtime (`veri_codegen_c::RUNTIME*`): emit/text (C literals from the parser's Rust-escaped text, locations, `squash`), gen (`Gen`: lines, temps, local names, field names), types (C names and definitions in the Rust backend's layout, `veq_`/`vclone_`), exprs, stmts (`match`, places), program (body `vb_` and wrapper `v_` per function), covers (`missing`). The checker's `TNode` carries tags (`local` of Variant/Is/Arm) and `places` (the variant field each arm binding reads). Test: `compiled_compiler_runs_like_the_interpreter` (at least 50 programs of tests/golden/run and examples run like the interpreter).
- Module cycles: modules of one package may use each other (veri-cli src/load.rs `module`: a path on the loading stack in the same package is returned as is; across packages V0128). A `use` of the main file's own `module` path is the main file (`Loader.main_path`). Tests: run/module_cycle.vr (+ run/parity/), package/cycle; examples/evaluate.vr (+ examples/calc/).
- `unsafe:` blocks (`ExprKind::Unsafe`, a block expression like `match`; `ContractKind::Trusted` lines lead it, `BlockCtx::Unsafe`): the checker (src/trusted.rs) makes `TExprKind::Unsafe { lowered, body, result, trusted }`; backends run `lowered` (`{ let result = body; Assert(trusted, TContract.trusted); result }`, message `TContract::failure`); the prover (control.rs) havocs what `body` changes (`havoc_loop`), makes `result` fresh, assumes the lines; strength skips the block. No `return`/`break` out (V0158). `veri trust` (veri-cli src/trust.rs). Tests: run/unsafe_block.vr, trap_trusted.vr, check/err_unsafe_return.vr, syntax/err_unsafe_untrusted.vr, err_trusted_outside.vr, prove/unsafe_block.vr, explain/unsafe_block.vr, trust/*.vr; examples/isqrt.vr.
- Views in modules: `pub view`/`pub style` (parser `ui_name` reads `alias.name` after `style:`/`to:`); the checker keys views and styles by qualified name (`check_styles`/`check_views` walk every module, `ui_key` resolves aliases, `Checker.ui_public`); the theme is the main file's (theme values evaluated in module 0); CSS classes `s-ui-parts-card` (`class_name` in veri-codegen-web); `veri_slop::theme_uses` counts uses across files. Tests: web/modules.vr (+ web/widgets/parts.vr), check/err_view_module.vr (+ check/mods/panels.vr); examples/scoreboard.vr with examples/ui/panels.vr.
- `todo()` (`TExprKind::Todo`, `TODO_REACHED` in tast.rs, type `Never`): traps in every backend, a never-holding goal in the prover, a V0143 stub in veri-slop (`Found.todos`).
- JSON trees: serde derives on the AST (spans skipped, lists and flags default), veri-ast src/json.rs nests and flattens the arenas; `veri ast --json`, `veri fmt --from-json`. Tests: tests/golden/json, `json_round_trip` in tooling.rs.
- Channels: `Channel[T]` is `Ty::Shared(Ty::Array(T))` (written only as `Channel[T]`, printed so by `ty_name`); `TaskOp::Send`/`Receive` (`receive` gives `Option`, never waits; wasm runtime `shift_slot`). `send` moves its value (ownership.rs). Tests: run/channels.vr, explore/channel_sum.vr, check/err_channel*.vr; examples/pipeline.vr.
- Lock levels: `Lock[n]` (AST `TypeExprKind::Number`, only as a lock's level) is the distinct type named `Lock[n]` (`lock_type(Some(n))`, `tasks::lock_level`); veri-check src/lock_order.rs walks bodies following held levels with per-function summaries; V0157. Tests: check/err_lock_order.vr, err_lock_level.vr; examples/accounts.vr.
- `rand`/`clock`: `random(lo, hi)`, `now()` (`TExprKind::Random`/`Now`); the generator, constants and env names in veri-ast tast/outside.rs; `veri_interp::Outside` (seed, state, fake clock, taped and read readings) passed to `run`; CLI `outside_from_env`; C runtime_outside.c, JS host.js `veriDraw`/`veriNow`, wasm imports `random`/`now` (host.c `veri_host_random`). Tests set `VERI_SEED`/`VERI_CLOCK` to `TEST_SEED`/`TEST_CLOCK` for compiled programs. Traces keep `seed` and `clock`.
- `s.byte(i)`: `TExprKind::Byte` (Check::Op), trap text `outside::byte_out_of_bounds`; C `veri_byte`, JS `veri_byte`, wasm runtime `byte_index`; prover `str_byte`.
- Standard library: crates/veri-std (`MODULES`, `source`, `file_name`) holds std/math.vr (`@level proved`), std/text.vr and std/collections.vr (`Map`, `Set`; `get` copies, through `.clone()` on a type parameter, which is the value itself in a copy where the type is copied: `Checker.in_instance`); the loader (veri-cli src/load.rs `module`) serves `use std.x` from it as file `std/x.vr`; builds do not re-prove std (`erasure` in build.rs skips functions in `std/` files). crates/veri-cli/tests/std.rs: formatted, grammar, check without warnings, `veri test`, prove (math completely, text with no V0300). Golden: run/std_text.vr, std_math.vr, std_collections.vr, generic_clone.vr, trap_std_requires.vr, check/err_std_missing.vr; examples/tally.vr, word_count.vr.
- P7.5 (started): beyond the core, the checker in Veri checks `unsafe:` blocks (check/trusted.vr lowers them to `let result = body`, asserts with `flag` set, `result`; V0158 for `return`/`break`), `random` and `now` (effects `rand`/`clock`, V0133 in contracts outside `assert`), and refinement types (`TypeDef.pred`: a `Sig` `where` of the type with `member` -2, checked by `code.predicate`; `expr_mode` wraps refined values in `Unwrap` and unrefines the hint; `rules.coerce` adds `Refine` where a refined type is expected; emit `stmts.refine_check`).
- Selfhost modules: the stages in Veri read a program bundle (`veri_cli::program_bundle`, src/bundle.rs: `FILES n`, then per file `PATH BASE LINES NAME ALIAS:INDEX...` and its lines; check/front.vr `read_files`, `parse_all`, `check_all`). The checker keys types and free functions by qualified name (`Checker.key`, `resolve` with V0100/V0127, `alias`; `TypeDef.home`/`public`, `Sig.home`; `enter(m)` sets the current module and level); spans are global (`tree.shift`) and printed per file (` in NAME`). `Gen.files` places locations; `text.ident` cleans dots in C names.
- Untrusted text in the checker in Veri: type `Untrusted[Str]` (decls.resolve), `read_line` (`ReadLine`), `Untrusted(s)` (`Wrap`), interpolation, `len`, `byte`, slices, `to_i64` and comparisons (`rules.plain_text` adds `Unwrap`); the backend erases it (`types.erase`). The checker now covers every selfhost source.
- P7.7 done: crates/veri-cli/tests/bootstrap.rs: selfhost/compiler.vr built by Rust compiles itself; the result compiles itself to the same C (fixed point) and builds a checker that agrees with veri-check.
- Generics in the checker in Veri (check/generics.vr): a generic type `Pair[A, B]` is the `TypeDef` named `Pair[$A, $B]` (`params`, `args`, `origin`, `stem`; `find_generic`, `stem_of`); copies `Pair[i64, Str]` are made by `instance` (filled by substitution, `fill_all` once templates have fields; nesting over 64 is V0119). A generic function's `Sig.generics` are `$`-parameters; its body is checked open (`c.env`) and dropped; check/infer.vr `call` unifies arguments and the hint, makes a copy (`instance_fn`: `Sig.origin`, `args`, name `f[i64]`) checked by `check_instances`, which also puts every body at its function's index. In the backend `text.ident` names copies (`Pair_Li64_Str_J`); generic templates are skipped.
- P8.1 done: macros. AST `ItemKind::Macro(MacroDecl { name, params, body: MacroBody::{Expr, Block}, comment })`, `ExprKind::MacroCall { name, args }` (parser src/macros.rs; `macro` is a word only at an item's start). crates/veri-macro: `expand(asts, uses)` copies bodies into the caller's arena (copy.rs: every node gets the call's span, parameters become the argument nodes, declared names get a `__N` suffix from names.rs), splices block macros into their block, loops until no call is left (depth over `MAX_DEPTH` = 32 is V0160), and drops macro items. The loader keeps `Program.asts` (as written: fmt, slop, context, diff) and `Program.expanded` (checked). `veri expand`. The selfhost parser and formatter read and print macros; the checker in Veri leaves them outside. Tests: run/macros.vr, run/macro_module.vr (+ run/macro_lib/), check/err_macro_*.vr, syntax/err_macro_body.vr; examples/macros.vr.
- Next: P7.5 (traits, state types, secrets, tasks, units, views, attributes), P7.8 (files and programs), P7.9 (every tool in Veri), P8.2 (code macros); P6.2 proof export needs a proof assistant installed (docs/PLAN.md).
