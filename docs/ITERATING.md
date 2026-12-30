# Adding or changing a language feature

Work through this list in order. Skip a step only when the feature does not touch that stage, and say so in the commit message.

1. **Spec first.** Write down the syntax and meaning in docs/SPEC.md (or docs/PHASE1.md for phase-1 scope). If you made a choice the spec did not force, add it to docs/DECISIONS.md with a reason.
2. **Lexer** (`crates/veree-lexer`): add any new token or keyword. Update the keyword table. Add a `veree tokens` golden test if the token is new.
3. **AST** (`crates/veree-ast`): add the node to the parsed AST, with a span. Add a typed-AST node if the checker produces one.
4. **Parser** (`crates/veree-parser`): parse the new form. Reject forms ruled out by "one way to write it" with a diagnostic that says what to write instead.
5. **Formatter** (`crates/veree-fmt`): print the canonical layout. Add any rewrite of an equivalent spelling into the canonical one. Check that formatting twice equals formatting once.
6. **Checker** (`crates/veree-check`): names, types, mutability and any new rule. Every new error gets a new stable code (`V....`), a message and a hint. Never reuse or renumber a code.
7. **Interpreter** (`crates/veree-interp`): evaluate it, with runtime checks for anything that can trap.
8. **C backend** (`crates/veree-codegen-c`): generate C that only uses defined behavior. Traps must print the same message as the interpreter.
8a. **WebAssembly and JavaScript backends** (`crates/veree-codegen-wasm`, `crates/veree-codegen-js`): the same, with the same messages; runtime helpers go in `runtime/` (wasm) and `runtime.js`, and anything the host does in `host.js`.
8b. **Prover** (`crates/veree-prove`): give every new runtime check a proof goal at the same place, with the same meaning, and encode the new expression for Z3 (or report its goals as V0301 if it is not modeled). Add a `tests/golden/prove` test with one possible counterexample.
9. **Golden tests** (`tests/golden/`): one passing program and one test per new error. Run `cargo insta review` and read the diff.
10. **Differential test:** the passing program must give the same output under `veree run`, the compiled C, WebAssembly and JavaScript.
11. **Example** (`examples/`): add or update a small program that uses the feature. It must already be formatted.
12. **Docs:** update docs/SPEC.md and docs/DECISIONS.md, and the README if a command changed.
13. **Gate:** `cargo test` and `cargo clippy --all-targets -- -D warnings` pass. Commit with a message that says what and why.
