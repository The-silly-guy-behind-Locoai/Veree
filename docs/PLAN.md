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
- [ ] **P2.2:** proved checks are dropped from the C output; failing inputs are saved as tests.
- [ ] **P2.3:** `veri explain` and the spec strength check.

## Long-term plan

docs/SPEC.md's "Build roadmap" is the full plan. Phase 1 above is a cut-down first step of its roadmap phase 1. After phase 1:

- [ ] **Phase 2, proving:** connect Z3 so `requires`, `ensures` and loop invariants are proved before the program runs, and drop runtime checks that are proved. Add the spec strength check, `veri explain`, and failing inputs saved as tests.
- [ ] **Phase 3, safety:** ownership, borrows, effects, refinement types, units of measure, state types, linear types, `Secret[T]`, `Untrusted[T]`, resource contracts, and the proof levels from `sketch` to `proved`.
- [ ] **Phase 4, more targets:** WebAssembly, then JavaScript, then native code with Cranelift (debug) and LLVM (release).
- [ ] **Phase 5, AI and package tooling:** `veri context`, `veri diff`, anti-slop rules, grammar export, effect permissions, automatic version numbers, record and replay, and the concurrency explorer.
- [ ] **Phase 6, web and certified:** the `view` layer for HTML/CSS, and proof export to Lean, Rocq and Isabelle.
- [ ] **Phase 7, self-hosting:** rewrite the compiler in Veri itself. The Rust compiler then becomes the bootstrap.
