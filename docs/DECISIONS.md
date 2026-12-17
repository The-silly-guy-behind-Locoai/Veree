# Decisions

Each entry: the decision, then the reason. Newest entries go at the bottom.

## Made before the first session

1. **Implementation language: Rust, stable, 2024 edition.**
   Reason: enums and `match` fit compiler code, the strict compiler catches mistakes early, and the crates needed later (Z3, Cranelift, LLVM, WebAssembly) exist.

2. **One Cargo workspace, one crate per stage:** veri-diagnostics, veri-lexer, veri-ast, veri-parser, veri-fmt, veri-check, veri-interp, veri-codegen-c, veri-cli. The binary is named `veri`.
   Reason: clear boundaries between stages; each stage is a plain function that can be tested and replaced on its own.

3. **Hand-written lexer and recursive-descent parser.** No parser generators.
   Reason: error messages stay under our control.

4. **Arenas, not pointer trees.** The AST and the typed AST live in arenas addressed by typed IDs (for example `ExprId(u32)`). No `Rc`/`RefCell` trees. Every node keeps its source span. The typed AST is separate from the parsed AST.
   Reason: cheap to build and traverse, easy to attach side tables (types, proofs) by ID, and no borrow-checker fights.

5. **Two backends in phase 1:** a tree-walking interpreter (`veri run`) and a C11 backend (`veri build --target c`) compiled with `cc`.
   Reason: the interpreter is the reference semantics; the C backend proves the design compiles; comparing them catches bugs in both.

6. **Allowed crates for now:** ariadne (error rendering), serde and serde_json (JSON output), insta (golden tests). Any other crate is recorded here with a reason.
   Reason: keep the dependency set small and auditable.

7. **In the C backend, leaking array memory is fine for now.**
   Reason: ownership comes in a later phase; freeing correctly now would mean inventing a memory model that will be replaced.

8. **Later crates, not added yet:** z3 (proving), cranelift (fast debug backend), inkwell (LLVM release backend), wasm-encoder (WebAssembly), salsa (incremental checking).
   Reason: not needed for phase 1; adding them now only slows builds.

## Made during phase 1
