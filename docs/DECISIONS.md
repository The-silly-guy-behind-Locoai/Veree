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

### Syntax and formatting (M1)

9. **The parser stops at the first syntax error.** The lexer reports all of its errors.
   Reason: error recovery is complex and its cascades confuse readers; one precise error is enough for the edit loop. Revisit with incremental parsing.

10. **Comments are part of the AST.** Own-line comments are statements (or items, fields, match arms). A trailing `# comment` may follow a statement, a field, or a block header. Comments inside `()`/`[]` are an error, and so is a comment line between an `if` block and its `elif`/`else`. A comment line that is dedented closes the blocks it is dedented out of.
    Reason: `veri fmt` must never lose comments, and each allowed position has exactly one printed form.

11. **`if`, `match` and `for` (block expressions) may appear only at the start of a statement, or after `=`, `return`, `assert` and contract keywords.** Their `elif`/`else` lines align with the statement that starts the `if`:
    ```
    let label = if x > 0: "positive"
    else: "other"
    ```
    Reason: a block ends its line, so a block expression must be the last thing on it. This keeps "everything is an expression" without braces.

12. **One-statement blocks.** A block whose only statement is simple (no nested block, not a contract) goes on its header line when the line fits in 80 columns, for every kind of block, including function bodies and match arms. Otherwise it goes on indented lines. A one-line block cannot contain `if`, `match` or `for`.
    Reason: the spec's rule, applied uniformly.

13. **The formatter does not wrap long lines in phase 1.** Expressions spread over several lines inside brackets are joined onto one line.
    Reason: line breaking needs a layout algorithm; deferred until programs get long enough to need it.

14. **Formatter rewrites:** `x = x op e` becomes `x op= e` for `+ - *` when the left operand is the same simple place (a name, field chain or index by name/literal); a final `return e` becomes `e`, and a final bare `return` is removed (or becomes `()` if it is the only statement); `-> ()` is removed; redundant parentheses are removed; trailing commas are removed; blank lines are kept (at most one), except at the start of a block; exactly one blank line separates top-level declarations; trailing comments are separated by two spaces.
    Reason: each is a second spelling of the same program.

15. **"Final position"** (for the `return` rule) means the function body's last statement, and recursively the last statement of each branch of an `if`/`match` that is itself in final position.
    Reason: `return` inside a loop or before more statements is a real early exit (the spec's `find` example uses `else: return Some(mid)` inside a loop).

16. **Chained comparisons** such as `lo <= result <= hi` are allowed and mean `lo <= result and result <= hi`, with the middle evaluated once.
    Reason: the spec's `clamp` example uses one.

17. **Contextual words are identifiers:** `true`, `false`, `forall`, `exists`, `result`, `old`, `distinct`. The other 34 keywords are reserved even when phase 1 gives them no meaning (`trait`, `impl`, `pub`, ...), and using one is an error that says so.
    Reason: matches the spec's keyword list; reserving now keeps today's programs valid later.

18. **Contract order is fixed:** `requires` lines before `ensures` lines; `invariant` lines before `decreases`.
    Reason: one way to write it.

19. **Number literals** have no suffixes, underscores or leading zeros. A float needs digits on both sides of `.` (so `0..n` is a range). The formatter keeps a float's source text (`1.50` stays `1.50`).
    Reason: one spelling per integer; float text is kept to avoid printing surprises. Canonical float spelling can come later.

20. **String escapes** are `\n \t \r \\ \" \{ \}`. An interpolation `{expr}` cannot contain quotes or braces.
    Reason: keeps the lexer simple and the formatter's re-escaping exact.

21. **Patterns** are `Variant`, `Variant(field, other: name)` (any subset of the fields in any order, binding by field name, with optional renaming), `Some(x)`/`Ok(x)`/`Err(x)` (one positional binding), `None`, and `_`. No nested patterns in phase 1.
    Reason: binding by field name was required; renaming is needed because Veri forbids shadowing.

22. **Rejected forms with targeted errors:** `while`/`loop`/`do` (use `for`), `x++` (use `+=`), `else if` (use `elif`), `?:` (use `if`), `!x` (use `not`), `/=` and `%=`, effects clauses `!`, and user-defined generics.
    Reason: each points the writer to the one way.
