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

- **Contracts are only checked at runtime.** Nothing is proved; that is phase 2.
- **Arrays cannot grow:** there is no `push`, slicing or `[x; n]`. An array is only ever a literal, so programs like a sieve over n elements cannot be written yet. The C backend never frees arrays (allowed for phase 1).
- **`Str` has no operations** besides interpolation and `==`: no length, slicing or iteration.
- **No `==` on structs, sum types, arrays, `Option` or `Result`;** use `match` instead.
- **One file per program.** There are no modules, imports, generics, methods or closures.
- **The parser stops at the first syntax error,** though the checker reports all type errors.
- **The formatter only breaks bracketed lists.** Long conditions and long function headers stay on one line.
- **Rare float-printing risk:** at some powers of two, C's `%.*e` search could choose one more digit than Rust's shortest representation. The differential test covers hundreds of computed values without a mismatch, but this is not proved (decision 42).

## The three best next steps toward phase 2

1. **Prove contracts with Z3.** This is the heart of phase 2. Translate each function's typed AST into verification conditions: weakest preconditions over the existing `TExprKind`, loops cut at their `invariant`s, `decreases` for termination, integers as bounded bit-vectors or as integers with overflow side conditions. Report each unproved clause as a diagnostic with a counterexample. The typed AST already keeps every contract with its span and source text, and `old(...)` values are explicit locals, so the encoding can start from what exists.
2. **Drop proved checks, and save counterexamples as tests.** Once a clause is proved, the interpreter and C backend can skip its runtime check; a decision table per contract keeps the two backends in step, and the differential test still guards them. Each counterexample Z3 finds becomes a golden run test, so failures found by the prover become permanent regressions. This also delivers the spec's `veri explain`.
3. **Grow the core so real programs can be specified.** Add growable arrays (`push`, slices, `[x; n]`) and `Str` length and indexing, with bounds as contracts (`requires i < xs.len`) that phase 2 can then prove. Add structured fix-its: each diagnostic's hint as a machine-applicable edit in the JSON. These are the smallest additions that let the examples become realistic verification targets and let an AI close the write, check, fix loop without a human.
