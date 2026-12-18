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
- **No traits or closures,** so generic code can only move, store and compare values (decision 69).
- **`self` is a copy,** so methods return changed values instead of changing them in place; `&mut self` needs borrows (phase 3).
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
