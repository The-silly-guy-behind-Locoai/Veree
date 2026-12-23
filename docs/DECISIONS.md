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

### Checker (M2)

23. **Integer literals default to i64** when the context gives no type, as in Go. `var total = 0` makes an i64; write `var total: i32 = 0` for an i32. A literal takes the type of the other operand (`x + 1`, `1 + x`) and of the expected type (annotations, parameters, return types). When a mismatch involves a variable that got i64 this way, the hint shows the annotation to add.
    Reason: full type inference is a large piece of machinery for phase 1; this rule is simple, predictable and still catches every mixing of widths.

24. **An integer literal where an f64 is expected is an error** (`x / 2` with `x: f64`), with a hint to write `2.0`.
    Reason: no implicit conversions, including for literals.

25. **`xs.len` is i64. An index may be i32 or i64.**
    Reason: phase 1 has no unsigned types; indexing is bounds-checked anyway, so allowing both widths loses nothing.

26. **Conversions:** `i64(x)` and `f64(x)` accept an i32; converting a value to its own type is allowed. `x.try_into[T]()` converts between integer types and returns `Option[T]`. There is no float-to-integer or i64-to-f64 conversion in phase 1.
    Reason: these are exactly the conversions that never lose a value.

27. **Comparisons:** `==`/`!=` work on numbers, bool, Str, `()` and distinct types; `<`, `<=`, `>`, `>=` on numbers and distinct numbers. Structs, sum types, arrays, Option and Result have no `==` yet. `==` on f64 is allowed (the spec's "checked floats" come later).
    Reason: equality on compound values needs a rule for each kind (derived equality, traits); deferred.

28. **`print` and string interpolation accept i32, i64, f64, bool and Str.** A distinct value must be unwrapped with `.raw` first.
    Reason: printing is explicit about what is printed; there is no general display trait yet.

29. **Distinct types wrap i32, i64, f64, bool or Str, and have no arithmetic.** Comparison works if the base type supports it.
    Reason: arithmetic on a distinct type (is `UserId + UserId` meaningful?) needs per-type opt-in; unwrap with `.raw` instead.

30. **Struct and variant constructors name every field, in declaration order.**
    Reason: one way to write it, and evaluation order matches declaration order.

31. **Names:** type and variant names share one namespace (variants are used without their type's name, as in `Circle(r: 1.0)`). `Some`, `None`, `Ok`, `Err`, `Option`, `Result` and `Str` are reserved, as are the built-in functions `print`, `old`, `i32`, `i64` and `f64`. No name may be declared twice in one function, including in an inner block (no shadowing, as the spec says).
    Reason: short constructors, and one meaning per name.

32. **`match` works on sum types, Option and Result only.** It must cover every case; `_` is allowed only on Option and Result (in phase 1 every user sum type is "your own"); an arm that can never match is an error.
    Reason: `if`/`elif`/`else` covers other values; the `_` rule is from the spec.

33. **Types of control flow:** an `if` without `else` has type `()`. `return`, `break`, `continue` and a `for:` loop with no `break` have type `!`, which fits any expected type. If and match branches must have the same type when the value is used; when it is thrown away, they need not agree.
    Reason: standard rules; `!` lets `for:` loops and early returns end a function.

34. **Must-use** applies wherever a value is thrown away: a statement that is not the block's last, the last statement of a loop body, of an `if` without `else`, and of a block whose value is discarded.
    Reason: the spec's rule, applied to every place a value can be dropped.

35. **Recursive types** are allowed only through an array (`children: [Tree]`).
    Reason: anything else has infinite size without a `Box` type, which comes with ownership.

36. **`main`** is optional for `veri check` and required for `run` and `build`; it takes no parameters and returns `()`.
    Reason: lets library-like files be checked; a program needs an entry point.

37. **`old(e)`** may use only the function's parameters; it is evaluated once on entry, after `requires`. `result` and `old` are only available in `ensures`.
    Reason: those are the values that exist when the function is called.

38. **`veri check`, `veri run` and `veri build` all reject unformatted files** (V0200), reporting it together with any type errors.
    Reason: the spec makes formatting part of the grammar; one rule for all commands.

### Interpreter and runtime semantics (M3)

39. **Evaluation order is left to right** everywhere: operands, call arguments, fields, array elements. In an assignment the target's indices are evaluated first, then the value, then bounds are checked and the store happens.
    Reason: one fixed order that the C backend can reproduce exactly (C itself leaves argument order unspecified).

40. **Integer division and remainder truncate toward zero** (`-7 / 2 == -3`, `-7 % 2 == -1`). Division or remainder by zero traps. `i64` minimum divided by -1 traps as overflow, and so does its remainder.
    Reason: matches C and Rust; the overflow cases have no representable result.

41. **f64 arithmetic follows IEEE 754 and never traps**: `1.0 / 0.0` is `inf`, `0.0 / 0.0` is `NaN`. `%` on f64 is C's `fmod`.
    Reason: the runtime-safety rules in phase 1 cover integers; checked floats come with refinement types.

42. **Printing an f64** shows the shortest digits that read back as the same value, in plain notation when the decimal exponent is in -5..16 (always with a fractional part, like `1.0`), and otherwise as `1.5e20`; special values print as `NaN`, `inf`, `-inf`.
    Reason: an exact, simple rule that both backends implement identically.

43. **Arrays are shared references**: `var b = a` makes `b` and `a` the same array. Structs and variants are copied.
    Reason: arrays are a pointer and a length in C. Ownership (phase 3) will make the sharing unobservable by moving `a`, so programs valid then will not depend on this choice.

44. **Runtime traps** print `runtime error at FILE:LINE:COL: MESSAGE` to stderr and exit with code 101. Messages name what failed: `integer overflow in `+` (i32)`, `division by zero`, `index 3 is out of bounds for an array of length 3`, `requires of `f` failed: TEXT` (at the call site), `ensures of `f` failed: TEXT`, `invariant failed: TEXT`, `decreases failed: ...`, `assert failed: TEXT`, `stack overflow: more than 10000 nested calls`. Only the file name (not its directory) is shown.
    Reason: precise, stable messages that both backends can produce byte for byte.

45. **Contract timing:** `requires` is checked on entry, then `old(...)` values are saved; `ensures` is checked when the function returns, including early returns. Loop `invariant`s are checked at the start of every iteration, after the loop variable is set. A `decreases` measure is checked at the start of every iteration: it must be at least 0 and smaller than at the previous iteration. Quantifiers evaluate their range once and stop at the first deciding element; chained comparisons stop at the first false link.
    Reason: these are the natural points to check each clause at runtime; phase 2 proves them instead.

46. **Calls may nest at most 10,000 deep.** Deeper recursion traps in both backends.
    Reason: gives both backends the same, defined behavior instead of a crash whose depth depends on the platform.

47. **`print` writes the value and a newline to stdout.** Booleans print as `true`/`false`.

### C backend (M4)

48. **One self-contained C11 file per program.** The runtime (`crates/veri-codegen-c/src/runtime.c`) is copied into the top of every generated file, then the types, then the functions. `veri build --target c x.vr` writes `x.c` next to the source and compiles it with `$CC` (default `cc`) using `-std=c11 -O2 ... -lm` into the executable `x`.
    Reason: no library to install or link; the file can be read, diffed and compiled anywhere.

49. **Every trapping or side-effecting operation gets its own statement and temporary.** Calls, checked arithmetic, indexing, array and struct construction are bound to `tN` variables in evaluation order; `and`/`or`, chained comparisons and quantifiers become `if` statements when their right side needs statements.
    Reason: C leaves the order of argument evaluation unspecified; this way the generated code has the interpreter's left-to-right order by construction.

50. **Integer arithmetic goes through checked runtime functions** (`veri_add_i64` and so on) written with pre-checks and widening, not compiler builtins.
    Reason: they are portable C11 with no undefined behavior, and they produce the interpreter's exact messages. Clang and GCC inline them at `-O2`.

51. **Each Veri function becomes two C functions:** `vb_f` holds the body; the wrapper `v_f` counts call depth, checks `requires`, saves `old(...)` values, calls `vb_f` and checks `ensures`. Every call passes its source location so a failed `requires` or a too-deep call reports the caller's position, as in the interpreter.
    Reason: early `return` in the body still runs the `ensures` checks, with no `goto`.

52. **C representation of types:** `i32`/`i64`/`f64`/`bool` are `int32_t`/`int64_t`/`double`/`bool`; `Str` is `{const char *ptr; int64_t len}` (bytes, not NUL-terminated); `()` is a byte; an array is `{T *ptr; int64_t len}` on the heap, never freed; a struct is a C struct; a sum type is a tag plus a union of one struct per variant with fields; `Option` and `Result` are a tag plus their payloads. A distinct type is a `typedef` of its base. Names are prefixed (`v_`, `V_`, `f_`, locals get `_N`) so no Veri name can collide with C keywords or the runtime.
    Reason: the simplest layout with value semantics for structs and variants and shared arrays, matching decision 43. Leaking arrays is allowed in phase 1.

53. **The f64 printer in C** finds the shortest digits with `%.*e` and `strtod` (1 to 17 significant digits) and lays them out with the same rule as the interpreter (decision 42).
    Reason: needs nothing beyond the C standard library. The differential test (`crates/veri-cli/tests/differential.rs`) prints hundreds of computed floats through both backends to keep them in step.

54. **The differential test** runs every program in `tests/golden/run/` and `examples/` through `veri run` and through compiled C, and requires identical stdout, stderr and exit code, traps included.
    Reason: the interpreter is the reference semantics; any difference is a bug in one of them.

### Hardening (M5)

55. **The formatter breaks long lists.** When a statement's line would pass 80 columns and its value ends in a bracketed list (an array literal or call arguments), each item goes on its own line with a trailing comma, and the closing bracket goes on its own line. Items still too wide are broken the same way. A single unnamed argument that is itself a list stays on the opening line (`print(describe(` ... `))`). Lists that fit are always joined onto one line. Other long lines (long conditions, long function headers) are left as they are for now.
    Reason: one canonical layout that stays readable; joining whatever fits keeps the layout a function of the AST alone.

### Completing the core (M6)

56. **Arrays grow with `xs.push(v)` and shrink with `xs.pop()`, which returns `Option[T]`.** Both need the array's variable to be `var`. In C an array is a pointer to a shared header `{ptr, len, cap}`, so a push is seen through every alias, as in the interpreter (decision 43). The buffer grows by doubling with `realloc`.
    Reason: the smallest pair of operations that lets a program build an array of any length; the spec's examples need them.

57. **Slices `xs[lo..hi]`, `xs[lo..]`, `xs[..hi]` and `xs[..]` make a new array (a copy);** for strings they are byte ranges. Bounds must satisfy `0 <= lo <= hi <= len` or the program traps; a string slice must also start and end on character boundaries. `s.len` is the length in bytes.
    Reason: copying keeps slices independent of later pushes without borrows (phase 3). Bytes are the only length that costs O(1), and the boundary check keeps every `Str` valid UTF-8.

58. **`Str.join(parts, sep)` is the one string function,** as in the spec's table of "the one way". It is called on the type name `Str`.

59. **`==` and `!=` work on every type, structurally:** arrays element by element, structs field by field, variants by tag and then fields. Floats inside compare as IEEE values, so `[nan] != [nan]`. Ordering (`<` and so on) stays numbers-only. A context-typed operand (`None`, `Some(..)`, `Ok(..)`, `Err(..)`, `[]`) takes its type from the other side, on either side.
    Reason: the spec's examples compare results with `== Err(Full)` and `== Some(1)`. Structural equality is the only meaning that needs no traits.

60. **`e is Variant` tests a variant of a sum type, `Option` or `Result` without binding fields,** with the precedence of a comparison. **`a implies b`** is allowed only in contracts and `assert`; it has the lowest precedence and groups to the right.
    Reason: both appear in the spec's contracts. `is` with bindings would be a second way to write `match`, so it takes no fields.

61. **A for-each loop reads the array's length once and each element when its turn comes.** If the array shrank in the meantime, the read traps as an out-of-bounds index.
    Reason: cheap in both backends and never reads freed or stale memory; there is no silent difference between them.

62. **String literals may appear inside `{...}` interpolation,** nested to any depth: `"{Str.join(xs, ", ")}"`.
    Reason: joining inside interpolation is the natural way to print a list.

63. **The parser recovers at item level.** After a syntax error it skips to the next line that starts in column 1 and goes on, reporting at most 20 errors. It also parses after lexer errors, and leaves out parse errors from the line of a lexer error up to the start of the next line, since those are almost always caused by it.
    Reason: an AI fixing a file wants every independent error in one run; recovery inside a function body would mostly produce follow-on noise.

64. **The formatter breaks long logical conditions and function headers.** A chain of `and`, `or` or `implies` that does not fit is wrapped in parentheses with one operand per line, each after the first starting with its operator. A header that does not fit puts one parameter per line with a trailing comma. These join again when they fit.
    Reason: the same layout rule as long lists (decision 55), applied to the two other kinds of long lines that real code has.

65. **The C float printer matches Rust's shortest representation exactly.** For each length it tries the correctly rounded decimal, then the decimals one unit above and below, because a power of two has a lopsided rounding interval. On an exact tie it takes the larger magnitude, as Rust does, where printf would round to even. The golden test `float_powers.vr` prints every power of two through both backends.
    Reason: byte-identical output is a hard rule, and the earlier version differed on about 1 value in 1,300 (found by printing 62,000 values through both backends).

### Methods and generics (M7)

66. **Methods live in `impl Type:` blocks. A method's first parameter is `self`, written without a type; a function in the block without `self` is an associated function, called as `Type.f(...)`.** A method is called only as `x.f(...)` and an associated function only as `Type.f(...)`; the other spelling is an error with a hint. `impl` works on structs, sum types and distinct types declared in the same file, and a type may have several `impl` blocks.
    Reason: one way to call each kind. `self` is a copy for now (as every argument is); `&mut self` waits for borrows in phase 3, so a method that "changes" a value returns the new one.

67. **Generic functions `fn f[T](...)` and generic types `type Pair[A, B]: ...` / `type Tree[T] = ...` are monomorphized in the checker.** A generic body is checked once with its type parameters as opaque types; that check reports every error in it. Each use with concrete types then gets its own copy of the type or function, checked again with errors suppressed (they were reported already), so the backends only ever see concrete types and did not change. Copies are named `Pair[i64, Str]` and `first[i64]`; in C they become `V_<id>_Pair_i64_Str_` and `v_<id>_first_i64_`, which cannot clash with user names because those never start with a digit.
    Reason: the spec says generics are monomorphized. Doing it in the checker keeps the interpreter and C backend unchanged, and checking the template once gives one error per mistake rather than one per use.

68. **Type arguments are always inferred, never written at a call:** from the arguments first, then from the expected type (`let s: Stack[i64] = Stack.new()`). If a parameter is still unknown, the error asks for a type annotation. `f[T](...)` and `x.f[T](...)` are errors (only `try_into[T]` takes one).
    Reason: one way to write a call. Every case the examples need is inferred from arguments or annotations, as with `None` and `[]` already.

69. **Without traits, a generic body may only do what works for every type:** move values, build and index arrays, use `Option`/`Result`, compare with `==`/`!=` (decision 59), and call other generic functions. Printing, interpolation, arithmetic and ordering on a type parameter are errors.
    Reason: these are exactly the operations whose meaning does not depend on the type. Traits (phase 3) will add bounds such as `T: Ord`.

70. **An `impl` block for a generic type repeats its parameters: `impl Pair[A, B]:`.** Methods may add their own: `fn paired[U](self, other: U)`.
    Reason: it names the parameters the methods use, the same way as the type declaration; the checker requires the same names, in order.

71. **Copying generic code must end.** A generic type that contains itself with a larger argument (`inner: [Nest[[T]]]`) is an error once copies nest 64 deep, and a program may make at most 2000 copies of generic functions.
    Reason: both would otherwise run forever or overflow the stack; real programs stay far below either limit.

### Modules (M8)

72. **A program is a main file plus the modules it uses. `use a.b` names the file `a/b.vr` in the main file's directory, which must start with `module a.b`.** `use` lines come right after `module` (if any) and before every declaration; the formatter sorts them. Each module is loaded once; modules that use each other in a cycle are an error (changed by decision 210: cycles are allowed within a package).
    Reason: the spec's `use net.http` form with a fixed path rule, so a name always leads to one file and no search path or manifest is needed yet. Cycles would make declaration order between files ambiguous.

73. **Another module's items are reached through the last part of its path: `use shapes.geo` gives `geo.Point`, `geo.area(s)` and `geo.Circle(...)`.** A module's own items are written plainly. Variant names in `match` patterns are never qualified: the matched value's type already says which type they belong to. Renaming on import is not supported, so two `use` lines with the same last part are an error, and so is a local variable named like a used module.
    Reason: one spelling for each reference; the spec allows renaming only to resolve a clash, which this rule reports instead.

74. **Only items marked `pub` can be used from another module: `pub fn`, `pub type` (with all its fields and variants), and `pub fn` inside an `impl` block for methods.** `impl` blocks only add to types of the same module.
    Reason: the smallest visibility rule the spec's `pub` needs. Private fields wait for constructors with invariants (phase 3); orphan-free `impl` keeps a method's home obvious.

75. **Each file of a program gets its own range of source offsets, one byte apart, so a span names its file.** Diagnostics and runtime errors show the file's path relative to the main file (`shapes/geo.vr:12:5`). Inside the compiler, items have qualified names (`shapes.geo.Point`); plain names stay plain in the main file, so single-file output did not change.
    Reason: spans stayed two integers and every stage kept its shape; only the lexer (a base offset), the renderer and the loader in the CLI know about files.

### Proving (P2.1)

76. **`veri prove` talks SMT-LIB to `z3 -in` over a pipe, one solver process per run, and needs no new crate.** Every goal is asked as `(push) (assert (not goal)) (check-sat) (pop)` with a 5 second timeout per query; `VERI_Z3` picks another binary and `VERI_SMT_LOG=file` saves the conversation. If Z3 is missing, `veri prove` says how to install it, and the proof tests skip with a message.
    Reason: SMT-LIB over stdin is Z3's stable interface; a subprocess keeps the build free of C++ bindings, and the other commands do not depend on Z3 at all.

77. **The prover walks the typed AST symbolically (crates/veri-prove), and every check the interpreter makes at runtime is a goal at the same place:** integer results within their type, divisors not zero, `i64::MIN % -1`, indexes and slices in bounds, each `requires` at each call, each `ensures` at each way out, loop invariants and `decreases`, and `assert`. A goal reached on several paths is proved only if it is proved on all of them. Integers are mathematical integers with explicit range goals; `/` and `%` truncate as in C.
    Reason: "proved" then means exactly "this runtime check can never fail", the property P2.2 needs to delete the check. Symbolic execution gives each goal its own path condition, so counterexamples are concrete.

78. **Functions are proved one at a time.** A call checks the callee's `requires` and then knows only its `ensures`, except for a function without `ensures` whose body has no loop and no `return`: that body is run in place (two calls deep at most), so small helpers like `size(self)` need no contract. Recursion is fine, since each function's proof uses only the contracts of what it calls. Stack depth (call-depth traps) is not proved.
    Reason: modular proofs stay fast and their failures point at one function; running tiny helpers in place avoids writing `ensures result == self.a + self.b` for every getter.

79. **A loop is cut at its invariants, as they are checked at runtime: when the body is about to run.** The prover shows (1) they hold the first time the body runs, (2) from any state where they hold and the body runs, they hold the next time, with every local the loop assigns made unknown; and (3) after the loop it keeps only what is proved at every way out (each invariant, the negated condition, a range loop's final counter). `decreases` must be non-negative at each iteration and strictly smaller at the next.
    Reason: it matches the interpreter's semantics, so a loop whose body runs zero or one times does not have to preserve anything, and the facts after the loop are sound even with `break`.

80. **Arrays are references into a heap: one SMT array of contents per element type, one of lengths, and one set of references in use.** Lengths are between 0 and 2^56 (no machine holds more); a reference read out of any value is in use. A call to a function that changes no existing array (it only changes arrays it made itself, from a literal or a slice) changes nothing; any other call may change exactly the arrays its arguments reach. A loop forgets only the arrays its body changes, when those are named by locals it does not assign; otherwise all of them. Every array in use and not changed keeps its length and contents.
    Reason: arrays are shared (decision 40), so a `push` through an alias must be seen; but forgetting the whole heap at every call or loop would make almost nothing provable. These frame rules are sound without alias analysis, and phase 3's ownership will make them exact.

81. **After a check, the prover assumes it held, except for contract clauses (`ensures`, invariants, `decreases`), which are each reported on their own.** Past a failing `x / y` the program would have trapped, so `x / y stays within i64` is not reported a second time for `y = 0`.
    Reason: one error per real problem; independent contract clauses still each say whether they hold.

82. **An unproved goal is error V0300 with a counterexample in the hint: the function's inputs, printed as Veri values (`b = Box(items: [], limit: 2)`), and, inside a loop, the values at the start of the failing iteration.** A goal the solver cannot decide, or one about something not modeled (string slices on character boundaries, `==` on values holding arrays or floats, float `%`), is V0301. `veri prove` prints `proved N of M checks` and exits with 1 when anything is not proved; `--json` prints the diagnostics.
    Reason: errors are data, as everywhere else in Veri; counterexamples in the program's own syntax are what an AI or a person needs to fix the contract or the code.

### Erasing proved checks and keeping failing inputs (P2.2)

83. **`veri build --target c --proved` proves the program first and leaves out of the C code every runtime check whose goals were all proved, on every path and at every call site.** Checks are named by the expression they belong to (`Check` in the typed AST: an operation, a for-each element read, or a contract clause), so the prover and the C generator agree without sharing code. Proved arithmetic becomes plain C arithmetic, proved indexes plain `ptr[i]`. Without `--proved` the output does not change, and the other commands never need Z3. The differential test also builds every program with `--proved` and requires the same output as the interpreter.
    Reason: this is the spec's proof erasure at its smallest. A flag rather than `@level proved` because levels need packages; a missing proof leaves the check in place instead of failing the build, since the checks that stay are still correct.

84. **A proved contract clause is left out only if evaluating it has no visible effect: it calls no function, prints nothing, and every check inside it is left out too.** Otherwise the clause stays, even though it cannot fail.
    Reason: a call inside a contract could print, trap on its own `requires`, or recurse too deep, and leaving it out would change what the program does. Locals that only erased checks read (ghost variables like `at` in max_of) are kept, cast to `void` so the C compiles without warnings.

85. **Every counterexample that can be written as a call is run: the program with `main` replaced by `let found = f(inputs)`, in the interpreter with a budget of a million calls and loop iterations.** The hint says whether the call traps (and with what message), runs cleanly (so the counterexample comes from a weak contract or invariant, not a bug), or does not finish. Strings in counterexamples are written as literals of the right length, or as the program's own literal when the model makes them equal to one; arrays longer than 12 elements, deep values and non-finite floats cannot be written, and such counterexamples are not run.
    Reason: telling a real bug from a weak spec is the most useful thing a counterexample can say, and the interpreter already defines what really happens. The step budget keeps a counterexample inside an endless loop from hanging the prover.

86. **`veri prove --save` writes each confirmed failing call to `tests/found/<file>/<function>-<n>.found` next to the source (a comment saying what failed, then the call), unless the same call is saved already. `veri test file.vr` runs every saved call again and fails while any still traps, does not finish, or no longer type-checks.** Runtime traps from `veri run` are not saved: the program itself reproduces them.
    Reason: the spec's "failing inputs become tests", kept as plain one-line calls that a person or an AI can read and edit. Saving is a flag so that proving never writes files unless asked. `test` blocks and `examples:` are left for later.

### Explaining specs and testing their strength (P2.3)

87. **`veri explain file.vr` prints every contract of every function as an English sentence, from fixed templates over the typed AST (crate veri-explain).** Comparisons become verbs ("is at most"), `a <= x <= b` becomes "x is between a and b, inclusive", quantifiers over `0..xs.len` become "for every index i of xs", `old(x)` becomes "x on entry", and `result` becomes "the result". Anything else is quoted as source in backticks. Loop invariants, `decreases` and `assert` are explained with their location. Generic functions are explained once, under their template's name.
    Reason: the spec asks for template text, so the sentence always says exactly what the formula says; a human reviewer then checks the meaning, not the syntax.

88. **`veri check --strength file.vr` changes the body (never the contracts) of each fully proved function that has an `ensures`, one change at a time, and proves that function again (crates/veri-prove src/strength.rs).** The changes: flip a comparison (`<`↔`<=`, `>`↔`>=`, `==`↔`!=`), move an integer literal by one in either direction, swap the branches of an `if`/`else`, delete an assignment or `push`, and return `0` (or `false`) instead of the body's value. A change that still proves is error V0302 and the command exits with 1. Functions whose checks are not all proved are skipped and listed.
    Reason: these are the spec's mutation operators. Re-proving only the changed function is enough, because every other proof uses only that function's contracts. Changes to contracts would test the proofs, not the specs.

89. **Changes that do not alter behavior are recorded once in `NAME.strength` next to `NAME.vr`, one `function: change` per line, exactly as the error prints it; they are counted as "reviewed as equivalent" and not reported.**
    Reason: some changes are equivalent (in clamp, `x < lo` and `x <= lo` both return `lo` when `x == lo`), and no prover can rule them out. The spec asks for a review file so each is judged once by a person; a plain text file next to the source keeps that decision in version control.

### Effects (P3.1)

90. **Two effects for now: `io` (prints, directly or through a call) and `diverge` (a `for:` or `for cond:` loop without `decreases`, directly or through a call).** A signature lists them after the return type: `pub fn f(x: i64) -> i64 ! diverge, io:`. The formatter sorts them alphabetically. Any other name is error V0129.
    Reason: these are the only effects phase 1 programs can have. `alloc`, `fail[E]`, `panic` and the platform effects need features that do not exist yet (allocation is invisible, there is no `?`, and every arithmetic operation can trap). Recursion does not count as `diverge`, because the call-depth limit always ends it with a trap.

91. **A `pub fn` lists exactly the effects it has: a missing one is V0130 (the hint gives the full clause), an extra one V0131. A private function's effects are inferred, and writing them is V0132.**
    Reason: the spec says effects are inferred inside a module and written on `pub` functions. Requiring the exact list keeps one way to write each signature, so the signature says precisely what the function does. Rejecting the clause on private functions keeps that one way: there is nothing to choose.

92. **Contracts (`requires`, `ensures`, `invariant`, `decreases`, `assert`, `old`) may only call pure functions (V0133). Effects are computed after type checking, on the typed AST, with calls followed to a fixed point; generic functions use their first copy.**
    Reason: a contract states a fact. If one printed, a `--proved` build (which leaves proved contracts out) would print less than the interpreter, and the differential test would fail. Computing on the typed AST makes method calls and generic calls plain calls, so one walk handles them all.

### Refinement types (P3.2)

93. **`type Percent = i64 where 0 <= self <= 100` declares a refinement type: a distinct type plus a predicate about `self`. The base may be i32, i64, f64, bool, Str or an array; refinement types cannot be generic yet.** The predicate is checked like a contract, may call only pure functions (V0133), and becomes a function `Percent.where` from the base type to bool.
    Reason: the spec's example syntax. Reusing the distinct type's representation (one `TypeDef` with an optional predicate) means the C backend, the prover's sorts and value printing need no new type. A function for the predicate lets every backend check it with an ordinary call, with the call-depth limit and messages unchanged.

94. **A refinement type converts both ways without being written. A value of the base type becomes a `Percent` wherever a `Percent` is expected: a typed `let`, an argument, a field, an element, `Some`/`Ok`/`Err`, a result, an assignment. That conversion goes through a checked `Refine` node. A `Percent` that is read (a local, a field, an element, a call result) is its base type at once. `Percent(x)` is an error that shows the one way to write it.**
    Reason: the spec says the fact is proved "wherever a value is created", and `head(xs)` is called without wrapping. Implicit checked creation is not an implicit conversion, since the value and its representation are unchanged. Reading as the base type means every operator, comparison and interpolation works on refinement values with no extra rules. Keeping a single form (`let p: Percent = 5`) keeps one way to write it.

95. **The refinement check traps with `refinement of `Percent` failed: <predicate>` at the value. `p += 1` on a refinement-typed place checks the new value after the update. `veri prove` proves each check (key `Check::Refine`) and assumes the predicate for every value of a refinement type it did not make: parameters, call results, fields, array elements and values after a loop. A proved check is erased from `--proved` builds only when the predicate's body is quiet (no call, no print, every check in it erased).**
    Reason: checking after the store is equivalent, because a trap ends the program, and it keeps the assignment's place evaluated once. Assuming the predicate on incoming values is what makes refinements useful to the prover: `fn head(xs: NonEmpty) -> i64: xs[0]` proves its bounds check with no `requires`. Counterexamples show refinement values as base values (`p = 100`), so the replayed call type-checks.

### Traits (P3.3)

96. **`trait Name:` holds function signatures, which mention `Self`, and `law`s. `impl Trait for Type:` provides exactly the trait's functions, with `Self` replaced by the type. A missing function is V0134, a different signature V0103, and an extra one V0121 (other methods go in a separate `impl Type:`). Only user types without type parameters implement traits for now, and traits have no type parameters or default bodies.**
    Reason: these are the smallest pieces that let generic code depend on behavior. Exact signatures keep one way to write each impl, and keeping inherent methods apart keeps each trait impl a complete, checkable unit. Generic impls, built-in types and defaults can come later without changing this syntax.

97. **Bounds are written on a function's type parameters: `fn fold[T: Monoid](xs: [T]) -> T`, with several traits joined by `+`. While the generic body is checked, `x.f()` and `T.f()` on a bounded `T` are typed from the trait's signature. Every concrete copy resolves them to the type's own methods. A call that makes a copy checks the bounds (V0134 names the missing `impl`).** `T.f()` calls a function without `self` on a type parameter, as `Type.f()` does on a type.
    Reason: generics are already monomorphized (decision 64), so traits add no runtime machinery: the copy calls the method directly, as the spec says ("trait calls cost nothing at runtime"). Checking the template against the bounds reports errors once, in the generic function, instead of in every copy.

98. **Inside a trait, its functions are called as `Self.f(...)`, not as bare `f(...)` as in the spec's example.**
    Reason: `Self.f()` is the same form as `T.f()` and `Type.f()`, so there is one way to call an associated function everywhere. A bare name would mean something different inside a trait than outside it.

99. **A law is a `bool` over its parameters. It is checked once with `Self` open, then once for each `impl`, and each copy becomes a function listed in `TProgram.laws`. `veri prove` proves that each copy returns true for all arguments, assuming evaluation does not trap (the checks inside belong to the functions it calls). Laws are never run, and the C backend leaves them out. Laws must be pure (V0133). `veri explain` says each law once per trait.**
    Reason: the spec has every `impl` prove the trait's laws. Proving in mathematical integers, with the callees' traps left to their own proofs, states the law about the values where it is defined. Otherwise associativity of a sum would fail only because of overflow, which `combine`'s own proof already reports.

### Ownership and borrows (P3.4)

100. **A value is copied when its type holds no array, and moved otherwise. Binding, assigning, returning, storing, and passing to an owning parameter move it; the local cannot be used again until it gets a new value (V0135). Only locals move: a field, an element, a loop variable or a borrowed parameter is part of something else, so taking it out is V0135 with a hint to `.clone()`. A local moved in a loop body, but declared outside it, is V0135 too.**
    Reason: arrays were shared references, so `var b = a; b.push(1)` changed `a` in the interpreter and in C. That aliasing is the kind of thing the spec rules out, and the prover had to model it with frame rules. With one owner per array, a write through one name is never seen through another. Limiting moves to whole locals keeps the check a simple pass over control flow, with no partial moves to track.

101. **Parameters are owned (`x: T`), lent (`x: &T`) or lent to change (`x: &mut T`). Each call site says which one it uses: `f(&xs)`, `f(&mut xs)` or `f(xs)`. A missing or extra `&` is V0136, with the exact fix in the hint. `self` is lent read-only, and `&mut self` lends it to change. A `&T` type is allowed only on a parameter, and `&x` only as an argument (V0136): borrows are never stored.**
    Reason: writing the borrow at the call keeps one way to write each call and shows the reader what a call may change. Borrows that live only for one call need no lifetimes: nothing can outlive what it borrows.

102. **`&mut` is copy-in/copy-out. The interpreter passes the value and writes the parameter's final value back to the argument's place. The C backend passes a pointer. The prover writes back the callee's final value, or a fresh value constrained by its `ensures`. A `&mut` argument is a `var` local or a chain of its fields and elements. In one call, a value lent with `&mut`, or moved, is not reachable through another argument (V0136), unless the two places differ in a field (`&mut p.a, &mut p.b` is allowed).** A borrowed array parameter cannot be replaced whole (`xs = []`), but its elements can change, and it can grow or shrink.
    Reason: without aliasing, copy-in/copy-out and pass-by-pointer behave the same, so the backends agree and the differential test holds. Keeping a borrowed array's identity lets the prover follow it through the heap as before.

103. **`x.clone()` makes a deep copy with new arrays. On a type that is copied anyway it is V0121 with the hint "remove `.clone()`". A slice of an array whose elements hold arrays also copies those elements.**
    Reason: a copy must be written out so that its cost is visible, and only where it does something. That keeps one way to write each copy. Slices already made a new array; copying the elements too keeps one owner for every inner array.

104. **The prover uses ownership. Arrays reached through different parameters are distinct, except two read-only borrows of the same value. After a modular call, the arrays a `&mut` parameter holds are its old ones, ones moved into the call, or new ones. A counterexample for a function with borrowed parameters replays with setup lines, as in `var n = 5` followed by `bump(&mut n)`; a `.found` file holds those lines.**
    Reason: these facts follow from the checker's rules, and the prover needs them. Without them, `self.size()` after `self.back.push(x)` could not be proved, because `front` might be `back`. They also keep a `&mut self` call from seeming to change unrelated arrays.

### Units of measure (P3.5)

105. **A unit follows a number type in brackets: `f64[m]`, `i64[cents]`, `f64[kg*m/s^2]`, `f64[1/s]`. Powers run from 2 to 9, and units with negative powers go after `/`. `veri fmt` writes each unit in one form: names in alphabetical order with powers summed, numerator first (`m*kg/s/s` becomes `f64[kg*m/s^2]`). The seven SI base units (m, s, kg, A, K, mol, cd) are built in. Others are declared with `type usd = unit`, have lower-case names, and are visible in every module. A unit that cancels out (`m/m`) is an error.**
    Reason: this is the spec's syntax, without the parts that need a numeric tower (Decimal, `to[ft]`). One written form per unit keeps one way to write each type. Units are global because they are a vocabulary, not behaviour, and a program with two meanings of `usd` would be a bug.

106. **`+`, `-`, `%`, comparisons and assignment need the same unit on both sides. `*` and `/` combine units, and a result whose units cancel is a plain number. A literal takes the unit it is expected to have (`let d: f64[m] = 120.0`, `d + 5.0`, `d < 0.0`), except as an operand of `*` or `/`, where it stays plain (`d * 2.0` is still meters). `x *= k` scales by a plain number. `f64[m](x)` gives a plain number a unit, `d.raw` takes the unit away, and `f64(d)` is an error whose hint points to `.raw`.**
    Reason: these are the rules of dimensional analysis. Letting literals take their unit only where the unit is certain avoids both noise (`f64[m](120.0)`) and the trap of `d * 2.0` becoming square meters. Conversions in and out are written, like distinct types (`UserId(n)`, `.raw`).

107. **Units are erased when checking ends: every `Ty::Measure` becomes its number type, so the interpreter, the C backend and the prover never see a unit. Printing a measure, by `print` or by interpolation, writes its unit after the number (`12.5 m/s`). The checker builds that text before erasing.**
    Reason: units cost nothing at runtime, as the spec says, and no backend needs a change. Printing the unit makes output self-describing, and it costs nothing at runtime because the text is fixed at compile time.

### Checked floats (P3.6)

108. **`==` and `!=` on floats, or on any type that holds a float (a struct, sum type, array, Option or Result), are V0137. `a.near(b, tolerance)` compares two values of one float type, measures included: it is `|a - b| <= tolerance`, so it is false when either side is NaN. `<` and `>` still work on plain floats.**
    Reason: rounding makes exact float equality almost always a bug (`0.1 + 0.2 == 0.3` is false), and NaN makes it non-reflexive, which breaks structural equality. A required tolerance makes the intent explicit. The spec's `Finite[f64]` for ordering needs refinements over every comparison; it is left for later, and decision 93's refinement types can already express it (`type Finite = f64 where self.near(self, 0.0)` rules out NaN, though not infinities).

109. **Float contracts are proved over IEEE-754 doubles (Z3's floating-point theory), so a proof means exactly what the program computes. That theory is slow. Comparisons and `near` usually decide within the 5-second limit, but many float arithmetic goals come back undecided (V0301).**
    Reason: proving float code over the real numbers would be unsound for rounding, and the runtime checks remain wherever a goal is undecided.

### State types (P3.7)

110. **A struct's type parameter may range over states: `type Conn[S: Closed or Open]:`. A state is written only as a type argument (`Conn[Open]`). It is checked against the list (`Conn[Ajar]` is an error naming the states), and no field may have a state as its type. Only structs have states. Type parameters are PascalCase here too, so it is `S`, not the spec's `s`.**
    Reason: this is the spec's form, kept to one rule for parameter names. A state is a fact about what a value can do, not data, so it never appears in a field.

111. **States are type arguments (`Ty::State`), so each state gets its own copy of the struct through the generic machinery. A value is built with ordinary struct syntax, and its state comes from the expected type (`fn open(d: Door[Closed]) -> Door[Open]: Door(name: d.name)`). A function generic over `S`, or `impl Door[S]:`, works in every state. `impl Door[Open]:` is an error whose hint is to write a function that takes `Door[Open]`.**
    Reason: reusing monomorphization means no new backend work, and a state change is just a function from one type to another. Methods for one state would need methods keyed by type arguments, which nothing else needs yet.

112. **Values of a state type move even though they hold no array (`TProgram.moves`), so after `close(c)` the old `c` cannot be used (V0135). A function that only looks at a value, or changes it within one state, borrows it (`&Door[Open]`, `&mut Door[Open]`).**
    Reason: the spec's guarantee ("`send` after `close` does not compile") needs ownership: if state values were copied, the old copy would stay usable after the transition.

### Linear and must-use types (P3.8)

113. **Attributes are written on their own lines before a type: `@linear`, `@must_use`. They apply only to struct and sum types, and `veri fmt` prints them in alphabetical order. Any other attribute is a syntax error that lists the known ones.**
    Reason: this is the spec's syntax. One attribute per line, in a fixed order, keeps one layout.

114. **A `@linear` value must be used up exactly once: moved into a call, returned, stored in another linear value, or taken apart by `match`. A local still holding one at a `return`, at the end of its function, or (if declared in a loop) at the end of an iteration is V0138. So is overwriting one, ignoring one as a statement, or cloning one. Functions in the type's own `impl` block may drop its values, and that is how a value is finally used up (`Tx.commit(t)`).**
    Reason: this enforces the spec's "a Transaction must end in commit or rollback". The type's own functions are its only exits, so a missing `commit` is a compile error everywhere else. Tracking runs in the ownership pass, which already follows moves through every path.

115. **A `match` on a linear value uses it up, and its bindings own their parts, which must be used up in turn. A type that holds a linear value in a field must itself be `@linear` (Option and Result are exempt), and an array may not hold linear values.**
    Reason: otherwise dropping the holder, or popping an array, would silently drop the linear value inside.

116. **A `@must_use` value cannot be thrown away as a statement (V0112), like Option and Result. A bound but unused value is not checked yet.**
    Reason: this is the spec's rule for the common mistake, calling a function for its result and ignoring that result.

### Secret values (P3.9)

117. **`Secret[T]` holds an integer, a Str or an array of integers. It is its own type, so it never fits where a bool, an index, a range bound or a printable value is expected. Allowed: `Secret(x)` to make one; `+`, `-`, `*` (and their op-assignments) with a secret or a plain value of the same base, giving a secret; `s[i]` with a plain `i` and `for x in s`, giving secret elements; and `s.len`, which is plain. `/` and `%` are errors (their time depends on the operands). Comparisons, ordering, `==` on types holding a secret, printing and interpolation are V0139. There is no `Secret[bool]`.**
    Reason: these are the spec's rules, enforced by types, which needs no separate information-flow analysis: a secret can only flow into other secrets. Lengths are public, as in most constant-time libraries, so `.len` and loops over a secret array are allowed.

118. **`a.ct_eq(b)` takes a secret and a secret or plain value of the same base, and returns a plain bool. It is the only way out of a secret. In C it reads every byte with no early exit (`veri_ct_eq`), and lengths that differ give false at once. The interpreter and the prover treat it as `==`.**
    Reason: the program has to learn something from a secret, such as whether a password matched. The result of an equality is that one bit, and computing it in constant time leaks nothing else. There is no general `reveal`, so the escape hatch is easy to find.

119. **Contracts may compare secrets, including ordering (`requires 0 <= a <= 1000`). In a contract, a secret operand is unwrapped to its plain value.**
    Reason: a contract holds on every run that does not trap, so its check always goes the same way and reveals nothing more than the trap itself. Without this, no contract could bound a secret, and arithmetic on secrets could never be proved free of overflow.

120. **`Secret[T]` exists only in the checker and is erased to `T` before the backends, like units. The written types of parameters and fields that held a secret are kept (`TProgram.written_params`, `written_fields`), so the prover writes counterexamples as `Secret(5)` and replays them. A trap (overflow, bounds) on a secret still happens, and wiping a secret's memory when it is dropped is left for later, with the C backend's memory management.**
    Reason: once checked, a secret behaves exactly like its value, so the backends need no changes. The trap is a crash that ends the program, and the prover can rule it out.

### Resource contracts (P3.10)

121. **`ensures alloc 0` promises that a function allocates nothing, directly or through anything it calls. The checker enforces it over the typed AST (V0140). Array literals, `push`, array slices, string interpolation, `join` and `.clone()` of array-holding values allocate, and so does a call to a function that allocates (a fixpoint over the call graph). Contracts are not counted. Only `alloc 0` is accepted.**
    Reason: the spec's main use is "this code never touches the heap", which needs no counting and can be decided exactly. Byte counts would depend on the backend's layout. `stack <= n` is left for the native backends, where stack size means something.

122. **`steps` is a built-in name in `ensures`, `invariant` and `assert`, like `result`. It means the loop iterations started plus the calls made since the function was entered, callees included. It is counted at runtime in the interpreter and in C, so a violated bound traps, and the prover follows it like any value. It means nothing in `requires` or `decreases` (V0140). A variable named `steps` cannot appear in a contract (V0140, rename it).**
    Reason: an ordinary contract is checked at runtime and proved when it can be, so a step bound works the same way, with no separate analysis. Making `steps` a keyword would take a common variable name; it is reserved only where it has a meaning.

123. **Work done while a contract is evaluated (calls in `requires`, `old`, invariants) is not counted.**
    Reason: otherwise a `--proved` build, which leaves proved contracts out, would count differently from a normal build. The count is about the code, not about checking it.

124. **The prover counts one step per call (plus the callee's steps: the body's when it runs in place, else a fresh non-negative number bounded only by the callee's own `ensures steps ...`) and one per loop iteration. At a loop cut, `steps` is unknown except for user invariants, and except that it never decreases. For a range or for-each loop whose body has no loops or calls, it is exact: `steps` at the start equals the steps before the loop plus the iterations so far. That fact also holds after the loop.**
    Reason: the common case, a simple loop, then needs no annotation (`ensures steps == data.len`). Loops with calls or nested loops need an invariant, as for any other quantity the prover cannot infer.

### Proof levels (P3.11)

125. **`@level sketch|checked|proved` is the first line of a file, before `module`. `checked` is the default, so files without the line behave as before. `certified` is an error that says Veri has no independent proof checker yet. The level belongs to every function written in the file (`TFn.level`), including generic copies made elsewhere.** (The `certified` part is replaced by 260.)
    Reason: this is the spec's syntax. Making the old behavior the default keeps every existing program valid.

126. **`sketch` relaxes only what phase 3 has: the format rule (the CLI skips that file) and the ban on `_` for your own sum types. `checked` is the current behavior. At `proved`, functions must finish (no `diverge` effect, V0141, reported where the loop is), and `veri build` proves the program, fails with the usual proof errors if a check in a `proved` function is not proved, and leaves out the proved checks of `proved` code (with no flag).**
    Reason: the spec says contracts become proofs at `proved` and checks are erased. `veri check` stays fast and needs no solver: the build is where a missing proof matters. A call from lower code into `proved` code keeps its `requires` check, because that goal belongs to the caller. So the boundary is checked at runtime, which is the spec's `assume_contract` behavior without a keyword.

127. **Code calls only code at its own level or higher (V0141), in contracts too.**
    Reason: otherwise proved code could rest on code whose contracts are only checked at runtime, and its proof would mean less than it says.

### Input and untrusted text (P3.12)

128. **`read_line()` is the one way to read input. It returns `Option[Untrusted[Str]]`: the next line without `\n` or `\r\n`, or `None` at the end. It has the effect `io`. Golden run tests and the differential test give a program the contents of `NAME.in` next to it, or no input at all.**
    Reason: phase 3 deferred `Untrusted[T]` until programs could read input. A line reader is the smallest input that makes the feature real, and an `Option` result needs no new error type. Test input in a file keeps runs repeatable, which the spec requires.

129. **`Untrusted[Str]` (only `Str`) is its own type, erased like `Secret`. It can be printed, compared (as plain text), measured (`.len`), sliced and interpolated, and an interpolation or slice of untrusted text is untrusted. It turns into something else only through `Html.escape`, `Sql.quote`, `ShellArg.quote`, `SafePath.check` or `.to_i64()`. `Untrusted(s)` marks trusted text as untrusted, for tests and for counterexamples.**
    Reason: these are the spec's rules. Taint follows the text through the operations that keep it text, so building a string around untrusted text cannot launder it. Printing to standard output is not an injection sink, so it is allowed.

130. **`Html`, `Sql`, `ShellArg` and `SafePath` are built-in distinct types over `Str`, made on first use. `Html(s)`, `Sql(s)` and `ShellArg(s)` accept only trusted `Str` (text the program built itself). A `SafePath` comes only from `SafePath.check`. The escaping rules are fixed in veri-ast tast/text.rs, and the interpreter and the C runtime implement them alike. The prover treats the results as unknown values.**
    Reason: a sink takes a safe type instead of `Str`, so injection becomes a type error. A programmer's own query text is fine, and the only way to put outside text into it is through a quoting function. A path cannot be made safe by quoting, so it has a validator instead.

131. **A copy of a generic function whose type arguments nest more than 64 deep is an error (V0121), like a generic type nested that deep. The limit of 2000 copies stays as well.**
    Reason: a function that calls itself with `[x]` used to make types nested 2000 deep before the copy limit stopped it. Every later pass over such a type then recursed 2000 levels, which overflowed a test thread's stack. Stopping at the same depth as generic types reports the real cause sooner.

### WebAssembly (P4.1)

132. **Phase 4 is split into P4.1 WebAssembly, P4.2 JavaScript and P4.3 native code, in that order (the order of docs/PLAN.md). Each new backend joins the differential test: its output must equal the interpreter's byte for byte, with and without `--proved`.**
    Reason: the differential test has kept the C backend honest since M4. A backend that passes it on every golden program and example implements the same language.

133. **The WebAssembly backend (crates/veri-codegen-wasm) writes the binary format itself, with a small encoder (encode.rs), and works from the typed AST like the C backend. It does not use the spec's shared VIR yet.**
    Reason: no new crates (CLAUDE.md allows only four), and no `wat2wasm` or wasm-capable clang is installed. WebAssembly's structured control flow (`block`, `loop`, `if` with results, `br`) maps directly onto Veri's expression-oriented blocks, so an intermediate form is not needed for correctness. VIR is worth building when a third backend (JavaScript) would share its lowering.

134. **The module imports a few functions from a generated Node.js runner (`NAME.mjs`): output, line input, traps (message and exit code 101), float formatting, `f64 %`, and the functions on text from outside. Everything else (memory, strings, checked arithmetic, bounds, contracts, equality, deep copies) is WebAssembly. `veri build --target wasm f.vr` writes `f.wasm` and `f.wasm.mjs` (named `f.mjs` until decision 141); run it with `node f.wasm.mjs`. WASI comes later.**
    Reason: shortest round-trip float printing is long to write by hand in raw WebAssembly, while JavaScript has the pieces (`toExponential`, exact BigInt arithmetic). The runner follows the C runtime's algorithm (candidate digits, one unit up or down, exact ties to the larger) so the digits equal Rust's. Keeping the imports few and plain makes moving to WASI a change of the runner only.

135. **Values in linear memory: i64/f64 directly; i32, bool and `()` as i32; everything else a pointer. `Str` is a length and the bytes; an array a shared header `{len, cap, data}` with 8-byte slots (as in C, every alias sees `push`); structs, sums, options and results are boxes with 8-byte slots. A struct box is copied before a field of it is changed (copy on write), and every enclosing struct on the place's path likewise, so boxes behave as values; within one call's `&mut` arguments a box is copied only once (`swap(&mut p.a, &mut p.b)`). Memory is a bump allocator and is never freed.**
    Reason: C copies structs at every assignment; copying only when a field is written gives the same values with far fewer copies and no aliasing analysis. Arrays already move rather than copy, so sharing their header is safe, exactly as in the C backend. Never freeing matches the C backend's arrays (decision in CLAUDE.md).

136. **A `&mut` argument that is a plain local is copied into an 8-byte cell, the cell's address passed, and the local read back after the call; a field of a local is passed as the address of its slot (after copy on write); a `&mut` parameter passed on is passed as the same address.**
    Reason: WebAssembly locals have no address. Copy-in/copy-out is the interpreter's semantics (`lent_back`), and the field case is the C backend's `&p.f`.

137. **The runner runs the module in a worker thread with a 256 MB stack limit.**
    Reason: Veri allows 10000 nested calls (each a wrapper and a body frame); Node's default stack overflows near 9000 frames of ours, which would turn a valid program into a crash.

138. **`erasable` (which proved checks a backend may leave out) moved from the C backend to veri-ast src/erase.rs.**
    Reason: every backend must leave out exactly the same checks, or `--proved` builds could differ between targets.

### JavaScript (P4.2)

139. **The JavaScript backend (crates/veri-codegen-js) writes one ES2022 module per program, laid out like the C output: a wrapper and a body for each function, and a statement and temporary for each step that can trap. `i64` is `BigInt`; `i32` and `f64` are `Number`; `Str` is a `Uint8Array` of UTF-8; arrays are `Array`s; a struct is an `Array` of its fields; a variant of a sum, Option or Result is `[tag, ...fields]`. The spec's VIR is still not built.**
    Reason: one statement per step keeps evaluation and trap order the interpreter's, as the C backend has shown. `BigInt` makes every `i64` operation exact, so overflow checks are plain comparisons with no tricks. Strings are bytes because Veri's `len` and slice bounds count bytes, and a JavaScript string counts UTF-16 units. With two backends written straight from the typed AST, the shared lowering VIR would give is still small: a third native backend is the time to build it.

140. **Structs are copied on write, as in the WebAssembly backend: before a field is assigned, every struct array on the place's path is replaced by a shallow copy. A `&mut` argument is a reference `[container, key]`: the field's struct or the element's array and its key, or for a local a one-element cell copied back after the call.**
    Reason: JavaScript arrays are references, and structs must behave as values. Copying only on a field write keeps assignment and argument passing free. References to slots give `&mut` the same meaning as C's pointers without boxing every variable.

141. **The Node.js host (output, input, traps, float formatting, the functions on text from outside, and starting the program in a worker with a large stack) is one file, crates/veri-codegen-js/src/host.js. The JavaScript backend puts it at the top of each module, and the WebAssembly runner includes it and adds only the memory glue. The WebAssembly runner is now `NAME.wasm.mjs`, so that `NAME.mjs` is the JavaScript program and building both targets keeps both.**
    Reason: one copy of the float algorithm and the input rules means the two node targets cannot drift apart. `.mjs` makes Node load the files as modules with no `package.json` and no warning.

### Native code (P4.3)

142. **Native code is made by compiling the WebAssembly backend's module ahead of time to AArch64 assembly (crates/veri-codegen-native), which `cc` assembles and links with a small C host. Cranelift and LLVM, which the spec names, are not used yet.**
    Reason: they are large crates outside the four allowed, and none is available offline here. The WebAssembly module already fixes every detail of the program's behavior and passes the differential test, so translating its ~75 instructions one by one gives a native program with the same output and little new code to get wrong. The cost is speed: no register allocation, and copy on write where C copies structs. Cranelift or LLVM can later take the same module (or VIR) as input.

143. **Each WebAssembly instruction becomes a few AArch64 instructions over fixed frame slots: the operand stack's height is known at every instruction, so stack slot k is `sp + 8 * (locals + k)`. Generated functions pass a pointer to their arguments in x0 and return in x0 or d0; x28 holds linear memory's base and x27 the globals' address, both callee-saved in C, set by C-callable entry stubs `veri_enter_main` and `veri_enter_alloc`.**
    Reason: this is the simplest translation that is obviously right: every value lives in memory between instructions, so calls (to generated code or to C) cannot disturb it, and any number of arguments works without the platform's rules for passing them on the stack, which differ between Apple and Linux.

144. **The host reserves 8 GiB of address space for linear memory (pages are backed only when touched), so memory accesses need no bounds checks, and runs the program in a thread with a 1 GiB stack. The host is the C runtime plus host.c, given to `cc` on standard input; `veri build --target native` writes only `NAME.s` and `NAME`. Native code is made only on arm64 macOS and Linux; elsewhere the command says to use `--target c`, and the tests skip it.**
    Reason: the generated code only touches memory the module allocated, as in WebAssembly engines that use guard regions. The large stack lets 10000 nested Veri calls fit, as in the Node.js runner. Reusing the C runtime keeps one implementation of float formatting, input and the text functions for C and native.

### AI tooling (phase 5)

145. **Phase 5 starts with the tools that need neither packages nor concurrency: `veri context`, `veri diff` (with the version bump `veri publish` would pick), `veri grammar`, the anti-slop rules, and record and replay. Effect permissions and `veri publish` wait for packages and a manifest; the concurrency explorer waits for tasks.**
    Reason: a feature counts only with a golden test and an example, and those three have nothing to run on yet.

146. **`veri context file.vr [symbol]` prints declarations as the formatter prints them, with each function's body cut down to the contracts at its top (a function with none ends without `:`). For a symbol it shows that declaration, every function, method, type or trait named by an identifier in its source (body included), and then every type and trait those headers name, until nothing changes; a type also brings its `impl` blocks. A comment directly above a declaration comes with it.**
    Reason: the spec asks for "the signatures and contracts a task needs". Choosing by identifiers rather than by resolved names is simple, works on files that do not check yet (the usual state while a model is editing), and can only include too much, never too little: an extra header costs a few tokens, a missing one causes a wrong guess. Printing through the formatter keeps the output in canonical form.

147. **`veri diff old.vr new.vr` compares the two main files declaration by declaration (functions and methods by name, types and traits by text; both files must check). Whether a changed `requires` or `ensures` got weaker or stronger is decided by Z3: each direction of the implication is asked as a small function appended to the new file, with the assumed contracts as its `requires`, the others as its body and `ensures result`, and only those functions are proved. Calls in old contracts therefore mean the new file's functions; a question that does not check there is "not decided". Generic functions, `&mut` parameters, `old(...)` and `steps` are not compared yet, and count as undecided.**
    Reason: reusing the prover through source code needs no second encoding of expressions from two programs into one solver session. A failed implication comes with a counterexample, which the report shows as an example input: the clearest way to show a reviewer what a weakening allows.

148. **The version bump follows the spec's table, with these readings: a weaker `requires` or a stronger `ensures` is minor (the function promises more); a reworded contract with the same meaning, a changed body, and any change to a private declaration are patch; an undecided contract change, a changed signature or type, and a changed allocation contract are major. Changes marked `[review]` (a weaker `ensures`, a stronger `requires`, a new effect, an undecided change) do not change the exit code yet; `veri diff` reports and exits 0.**
    Reason: when the prover cannot decide, assuming the worst is the only safe default for a version number. An exit code for "needs review" belongs with the CI and package work that will use it.

149. **`veri grammar` prints a GBNF grammar of Veri in canonical layout, over characters. Indentation is in the grammar: block, statement, `if`, `match` and `for` rules come once per depth, up to 8 levels of statements. Expressions have no precedence levels (an operand, then operator and operand pairs) and come in a flat form and a nested form for inside brackets, where the formatter breaks lines. The grammar is generated from a Rust description, so the same description is tested: an Earley recognizer checks that every canonical `.vr` file in the repository matches, and that ruled-out forms (`while`, braces, two-space indents, tabs, `++`, `?:`) do not.**
    Reason: a decoder needs a grammar that never blocks a valid program and blocks as much invalid text as it cheaply can. Precedence does not change which texts are valid, so leaving it out keeps the grammar small without accepting anything malformed. Canonical layout is the only layout `veri check` accepts, so constraining to it costs nothing and lets indentation be context-free (a fixed 4 spaces per level). The depth limit is the price of a context-free grammar; 8 levels is deeper than any example. A grammar that is printed but never run would drift from the parser; testing it against every file keeps it honest.

150. **The JSON-schema half of `veri grammar` (the spec's `--json-schema`) waits until the compiler can read a program back from JSON.**
    Reason: a schema for output nothing consumes would be untested.

151. **The anti-slop rules are a stage of their own (crates/veri-slop) that reads the syntax tree of each file, and they run only when the program has no other error.**
    Reason: they need nothing the checker computes. Veri has no shadowing, so names resolve exactly by scope on the syntax tree. Dead code reported next to a type error is noise, and a half-written function is often unused until its error is fixed.

152. **What counts as unused. A `let` or `var` that is never read (written-only counts as unused). A parameter that is neither read nor written (a `&mut` parameter that is only assigned is used). A pattern binding (the hint says to leave the field out, which patterns allow). A quantifier variable. A `use` line whose module name appears nowhere else. A private function or method that no root reaches: `main`, `pub` functions and methods, methods of `impl Trait`, laws and refinement predicates. Exempt: `self`, the parameters of `impl Trait` methods (the trait fixes them), and `for` variables (a loop may only count).**
    Reason: each rule targets dead code a generator leaves behind, and each exemption is a place where the unused name is forced on the writer. Calls are matched by name, so a private method that shares a name with a called one is missed; a missed finding is better than a false one.

153. **A stub is a function whose body has nothing but comments, contracts and `()`. `todo()` waits: Veri has no expression that can stand for a value of any type yet.**
    Reason: an empty body is the only stub the language can express today.

154. **A filler comment is a one-line comment whose words, apart from a short list of function words, all appear on the next line (identifiers split at `_` and capitals, plurals matched).**
    Reason: such a comment says nothing the code does not. Comments of more than one line and comments with any word of their own pass, which keeps false findings rare.

155. **At `sketch` the rules give warnings. `Diagnostic` has a `severity` (error by default); warnings render as `Warning`, and in JSON with `"severity": "warning"`. Only `veri check` shows them; `run` and `build` succeed silently.**
    Reason: a draft should run before it is finished, but its gaps should still be visible on request. Printing warnings from `run` would mix compiler output with the program's output.

156. **Not yet: "every `pub fn` needs `ensures` or `examples`" (29 of the 41 `pub fn`s in the repository have no `ensures`, and `examples` does not exist), duplicate blocks over 40 tokens, and one-use wrappers.**
    Reason: the first needs `examples` blocks to be fair to functions whose purpose is easier to show than to state; the other two need a measure of similarity and a package boundary that phase 1 does not have.

157. **`veri diff` and the replay of counterexamples check their generated programs without the anti-slop rules.**
    Reason: the questions `veri diff` writes are never called and may not use every parameter; generated code is not slop.

158. **A trace is a JSON file with the input a run read, what it printed, its trap message and exit code, and the program's path relative to the trace. `veri replay` runs the program as it is now on that input and reports the first difference, in the order a reader meets them: an output line, the error output, the exit code, recorded input left unread, input asked for after the recording ended.**
    Reason: reading lines and printing are the only effects Veri has, so they are the whole record; the spec's "result of every effect" reduces to them. Replaying the current program, not a saved copy, makes a trace a regression test for a run someone saw. The path is relative so a trace can live and move with its program. Replay uses the interpreter, which the differential tests tie to every compiled target.

159. **A package is a folder with `veri.toml` next to the main file: `[package]` (name, version) and `[deps]` (`name = { path = "...", effects = [...] }`). Dependencies are folders only; there is no registry. The manifest format is a small subset of TOML read by hand.**
    Reason: path dependencies are enough to give packages, effect permissions and version checks a real use, and a registry is a service, not a compiler feature. TOML is what the spec shows; the subset (sections, strings, string lists, one-line tables) is all a manifest needs, and no TOML crate is on the allowed list.

160. **Module `log.fmt.x` of dependency `log` is the file `fmt/x.vr` in `log`'s folder, and must start with `module log.fmt.x`. `use log` alone is an error: a package is not a module. A package's files may use only its own modules and its direct dependencies; the program's files may use only the program's modules and its direct dependencies. A dependency named like a folder of the program wins.**
    Reason: one rule for where a file is, with the package name in every module path, keeps names unique across packages without renaming. Using a dependency's dependency would make the program break when that package changes its own dependencies.

161. **Effects as permissions: a dependency "uses" an effect when any function in its loaded modules has it, whoever calls it. Every manifest (the program's and each dependency's) is checked against the packages it lists. `veri approve dep effect` adds the effect to `./veri.toml`, keeping the list sorted. A manifest that leaves `effects` out allows none.**
    Reason: the question a reviewer asks is "may this package do I/O at all?", not "does my code reach its I/O today"; a call added tomorrow should not need a new approval. Counting only loaded modules keeps unrelated parts of a large package from mattering.

162. **Manifests are added to the program's files after its modules, so a manifest error, or an effect a manifest does not allow, points at the line in that `veri.toml`.**
    Reason: errors are data with a place in a file, like every other diagnostic.

163. **examples/ subfolders (modules and packages) are now tracked: .gitignore keeps their `.vr` and `.toml` files. examples/money and examples/stats, which invoice.vr and report.vr use, had never been committed.**
    Reason: a fresh clone failed the example tests.

164. **`veri publish <folder>` keeps the last release as a copy of the package's .vr files and veri.toml in `.veri/release/`, meant to be committed. It checks every file, compares each with its released copy through veri-diff (asking Z3 about changed contracts in the new file), and takes the largest bump. A new file with public items is minor and a removed one major, as veri-diff rates added and removed functions. If veri.toml still has the released version, publish writes the smallest allowed version; a larger version is kept; a smaller one, or a version older than the release, is refused, and so is publishing with no change.**
    Reason: without a registry the release has to live somewhere, and a copy in the package is what `veri diff` already compares. Picking the version automatically when the writer left it alone is the spec's "automatic version numbers"; refusing a version the writer set too small is its "refuses to publish with a smaller bump than the specs require".

165. **A program reaches its own modules through its package name as well: in package `money`, `use money.cents` is `cents.vr` next to the main file.**
    Reason: a library's files refer to each other as `money.x`, as its users do, so each file can be checked (and published) on its own.

166. **Known limit: a module file in a subfolder of a package (`money/a/b.vr`) that uses other modules cannot be checked on its own, because the manifest is found only next to the main file, so `veri publish` stops with that error. Keep a library's modules at the top of its folder.**
    Reason: rare in practice so far; looking for the manifest in parent folders would change where every program's modules are found.

167. **`examples:` is a block after a function's `requires` and `ensures`, one `bool` expression per line. Each line is checked as a function of its own with no parameters (it cannot see the function's parameters), and `veri test` runs it in the interpreter. It fails when it is false or traps; a trap inside the function called, such as a broken `ensures`, is how an example catches a wrong spec. Examples are never compiled or proved.**
    Reason: concrete calls with results are the cheapest spec to write and to read, and running them against the contracts checks the contracts too. Checking each line separately keeps examples independent of the body. Proving them would add nothing that running does not show, and failures would be about the solver.

168. **`test "name":` is a top-level block of ordinary statements, checked like a function with no parameters, run by `veri test` (output discarded, a step budget of a million calls and loop iterations), never compiled or proved. `test` was already a reserved keyword; it is now used.**
    Reason: some properties need several steps (build a value, change it, look at it), which one expression cannot say. The name is a string so it can say what the test shows in words.

169. **Examples and tests are functions in `TProgram` like any other (so ownership, effects and generics apply to them), listed in `TProgram.examples` and `TProgram.tests`. Backends leave out `TProgram::not_compiled()` (laws, examples, tests); the prover and the `proved` level rules skip them.**
    Reason: reusing the function machinery gave checking, instantiation of generic calls and interpretation for free; one list of what is not compiled keeps the backends from drifting apart.

170. **`veri explain` lists a function's examples after its contracts ("For example: ..."), and `veri context` keeps `examples:` in headers but drops `test` blocks. `veri diff` treats examples as part of the body (a patch change).**
    Reason: examples are spec a reader or model needs; tests are code. Examples do not change what callers may rely on, so changing them is not an API change.

171. **The anti-slop rule "every `pub fn` has `ensures` or `examples:`" now applies, except to functions with effects (`! io`, `! diverge`), whose purpose is what they do rather than what they return. The 25 functions in the repository it found got an `ensures` or examples.**
    Reason: the spec asks for it, and examples make it cheap to meet. A function that prints has no result to give examples of.

172. **Property tests: `veri test` calls each function with an `ensures`, in the file given, 100 times with generated arguments and reports the first call that traps (a broken `ensures`, an overflow, a bad index), as source text. Arguments its `requires` (or a refinement's predicate) turns away do not count; if all are turned away the function is reported as skipped. Integers are mostly small, sometimes up to a thousand, and one time in twenty an extreme of the type. The generator is seeded by the function's name, so runs repeat exactly.**
    Reason: the spec's "property tests generated from contracts" give `checked` code a check of its `ensures` without Z3. Extremes are where overflows hide; they are found by `veri prove` as well, and a property test should not pass code the prover rejects. A fixed seed keeps `veri test` repeatable, as the spec asks of every test.

173. **`veri test` tests only the file given: its examples, tests and properties, not those of the modules it uses.**
    Reason: a module, or a dependency, is tested by running `veri test` on it; testing it again from every program that uses it repeats work and mixes reports.

174. **`veri new folder` writes `veri.toml` (version 0.1.0, no dependencies) and a `main.vr` with one function that has an example. It refuses a folder that exists and a name that is not snake case (the name becomes the package's module prefix).**
    Reason: the first file a person or model sees should already follow every rule, slop rules included, so the template is tested to check, pass `veri test` and publish.

175. **Tasks are `scope:` and `spawn:` blocks, parsed as contextual words like `examples:` (an identifier followed by `:` at the start of a statement), so no names become reserved. `spawn:` is allowed only directly inside a `scope:` (a loop or `if` in between is fine, another task is not), and a `scope:` waits for all its tasks.**
    Reason: structured concurrency from the spec. Statements rather than expressions keep the value of a task out of the language until channels exist.

176. **A task reads the variables of the code around it and changes none of them (V0149, also for `&mut` and methods that change their receiver); it cannot `return`, `break` or `continue` out of its block. Tasks share changing values only through `Shared[T]` cells (`Shared.new(v)`, `get()`, `set(v)`), whose copies reach the same cell, and order their work with `Lock`s (`Lock.new()`, `acquire()`, `release()`).**
    Reason: with no writes to shared variables there are no data races on them, and what a task sees is what the variables held when it was spawned, whatever the order. Cells and locks are the one place order matters, so the explorer only has to look there.

177. **A cell holds no arrays (V0150), cells and locks are not compared with `==`, and they cannot be printed.**
    Reason: an array in a cell would need copies on every `get` and `set` to keep value semantics, in five backends; numbers, text and structs of them cover counters and results for now. Comparing handles would make identity observable.

178. **Reading or changing a cell or lock is the effect `task`; making one is not. Contracts cannot use cells (V0133), `assert` can.**
    Reason: another task may change a cell between any two steps, so a contract about one would state nothing, and a `--proved` build may leave contracts out. `assert` runs where it is written, so it is a useful check in tests.

179. **Every backend runs a task to completion where it is spawned. A lock is a cell holding whether it is held, so in that order it is free or held by the running task: taking a lock already held, releasing a free one, spawning while holding a lock and ending a task holding one all trap, with the same messages everywhere (tast/task.rs).**
    Reason: running tasks in place needs no threads, so the interpreter, C, WebAssembly, JavaScript and native code stay identical and the differential test still compares them. The traps rule out the programs that could block in that order (a task waiting for a lock its spawner holds) or leak a lock. Real threads, channels and lock levels come later; `veri check --explore` covers the other orders.

180. **The prover treats a cell as an opaque value: each `get()` is unknown. It does not follow which task holds a lock, so lock and spawn checks are reported as not decided (V0301), and counterexamples show "a cell" or "a lock" and are not replayed.**
    Reason: anything the prover assumed about a cell could be broken by another task, so unknown values are the sound choice; following locks would need a model of the schedule.

181. **The concurrency explorer is stateless: every order is run from the start, and since the tree-walking interpreter cannot pause a task inside a call, a task is rerun from its start for each of its steps, replaying the results of the events it already performed from a log. Events are what another task can see or change: cell and lock operations, `spawn`, the end of a `scope:` that spawned tasks, `print` and `read_line()`.**
    Reason: it needs no threads, no unsafe code and no second interpreter, and between events a task only computes with its own variables, so the replay repeats exactly what it did. Rerunning costs time quadratic in a task's steps, which the step limit keeps small.

182. **`Shared.new` is a local event: performed at once and never a point where another task may go, but logged and replayed so a task gets the same cell in every run.**
    Reason: nobody else can know a new cell, so letting other tasks go there only multiplies the orders; replaying it keeps the cell's identity, which the tasks it is passed to depend on.

183. **The default order runs the newest task that can go, which is the backends' order. The explorer tries every order with at most two changes from it (`CHANGES`), fewest changes first, switching only to the first `--tasks` tasks (default 3) within the first `--steps` steps (default 50), and stops after 10 000 orders. It reports the first order whose output, runtime error or deadlock differs from the default order's.**
    Reason: bounding changes from a deterministic schedule (delay bounding) finds most concurrency bugs with very few changes, and fewest first makes the reported order short. Comparing outcomes, not memory accesses, reports only differences a user can see, and data races on variables cannot happen (decision 176).

184. **`view` is a keyword again (no longer reserved only); every other word of the view layer (`style`, `state`, `text`, `button`, `on click`, `image`, `alt`, `link`, `to`, `column`, `row`, `gap`) is a word only where it appears, as `examples` and `scope` are. A view's lines are nodes, not statements: a view holds no code except its expressions and its click handlers.**
    Reason: no existing program loses a name, and keeping code out of the node list keeps a view a description of what it shows, which the grammar can state exactly.

185. **Each expression of a view and each click handler becomes a function of the names in scope there: the view's parameters, its states, then the variables of the `for` nodes around it. They are borrowed (`&T`); a handler takes the states as `&mut` and may replace them whole. A value of a type that moves is copied out (`.clone()` is added). These functions are checked like any code, listed in `TProgram.view_fns`, skipped by every backend but the web one, and must have no effects (V0153).**
    Reason: reusing functions reuses the checker, the ownership rules and the JavaScript backend unchanged; only handlers changing only states is the spec's rule that state changes only in event handlers; purity keeps a redraw free of side effects.

186. **A style's values are written out, never computed: sizes are whole pixels (`padding: 16`), colors `"#rgb"` or `"#rrggbb"`, `bold`/`italic` are `bool`, `align` is `"left"`, `"center"` or `"right"`. An unknown property or a wrong value is V0151. The spec's `theme.text` waits for constants.**
    Reason: CSS is static, so a style can be checked completely at compile time, contrast included; a fixed list of properties keeps misspellings from passing silently.

187. **A style that sets `color` or `background` must give a WCAG AA contrast of at least 4.5 to 1 between them, the missing one taken from the page (black text on white), else V0152. Styles of nested elements are not combined.**
    Reason: the check is exact for each style and covers the common mistake (pale grey text); combining styles would need layout knowledge the checker does not have.

188. **An image's `alt` is required by the grammar and may not be a blank literal (V0154); a link goes only to a view without parameters, by name; a page starts at `view App():`, and `#/Name` in the address shows another parameterless view.**
    Reason: alt text and working links are the spec's checks that plain HTML cannot make; hash routing needs no server.

189. **The view runtime draws the whole page again after each click. States are kept by where a view is shown (its view's place, the node's number and the indices of the `for` nodes around it), set from the parameters the first time the view is shown and not reset when its arguments change. After a redraw, the focus returns to the element at the same place.**
    Reason: redrawing everything is the simplest way to show exactly what the views say; keyed states survive it; returning the focus keeps keyboard use working, the main cost of redrawing.

190. **The web target is tested with a Node.js driver and a small stand-in for the DOM (veri-codegen-web src/driver.mjs) that prints the page as a tree after each action in NAME.do; the interpreter does not run views, so views have no differential test yet. Examples with views also have a `main`, so the differential test still covers their functions. Only the main file's styles and views are read.**
    Reason: no browser is needed to test pages; a second view runtime in the interpreter would test the runtime against itself rather than the functions, which the differential test already covers.

191. **`input "Label" bind: name` is a text field inside its `<label>`, changing the `Str` state `name` of its own view on every key typed; the label may not be a blank literal (V0154, now `no_text_alternative`), and the state must exist and be a `Str` (V0153). After the redraw the field gets the focus and its caret back.**
    Reason: a field without a label is the most common accessibility error, so the grammar requires one; binding only to a `Str` state keeps parsing in ordinary code, where its failure is a `Result` the program handles.

192. **`todo()` is a built-in of type `Never` that traps with "todo() reached: this code is not written yet". Every backend runs it; the prover reports it as a goal that never holds ("`todo()` is never reached"), with an input that reaches it; the anti-slop rules report each `todo()` as a stub (V0143), a warning only at `sketch`.**
    Reason: a draft can be run and tested before it is finished while the unfinished places stay visible; reusing the stub rule keeps one code for "not written yet", and a proof cannot count code that does not exist.

193. **Two anti-slop rules on the shape of functions. A function or method whose body is the same text as an earlier one's (comments and indentation left out, at least three lines) is V0155. A private top-level function whose only statement calls another function with its own parameters in order (each plain or lent), and which is called from exactly one place, is V0156. A contract or an example in the wrapper exempts it.**
    Reason: copied bodies and forwarding functions are the commonest filler in generated code. Comparing text finds copies exactly and never wrongly; a wrapper with a contract states something its target does not, and one used in several places gives a shared name.

194. **`veri ast --json` writes the syntax tree as nested JSON: each child sits where it is used (`{"expr": KIND}`, `{"block": {...}}`, `{"type": KIND}`), enums as serde writes them, spans left out. `veri fmt --from-json tree.json` reads it (missing lists and flags are empty and false), prints it with the formatter and writes `tree.vr`, after checking the text parses back to the same layout.**
    Reason: a model that writes structure instead of text cannot make a layout mistake, and going through the canonical printer gives one source of truth: everything after it (checking, errors with locations) works on ordinary source. Serde's derived form keeps the JSON in step with the tree for free; nesting it makes it writable by hand, which the arena form with numeric IDs is not.

195. **A program may have one `theme:` block of named, written-out values; a style uses one as `theme.name`, and the value is checked against the property that uses it and put in the CSS directly. Contrast is checked through theme values. A theme value no style uses is V0142.**
    Reason: the spec's `theme.text` needs named values, and putting them in at compile time keeps every style checkable, contrast included; CSS variables would only matter for switching themes at run time, which views do not do yet.

196. **A `Channel[T]` is a queue between tasks: `Channel.new()` (its type comes from the context), `ch.send(v)` adds `v` at the end, and `ch.receive()` takes the oldest value as `Some(v)`, or gives `None` when nothing waits. It never blocks. Unlike a cell, a channel may carry arrays: `send` moves its value, so the value has one owner before and after. Underneath, a channel is a cell holding an array (`Shared[[T]]`, which a program cannot write itself), so every backend reuses its cells and arrays, and the checker prints the type as `Channel[T]`. `send` and `receive` are the effect `task` and events for the explorer; the prover knows nothing about what `receive` gives.**
    Reason: tasks needed a way to hand back results that hold arrays, which cells cannot carry. A `receive` that waits would deadlock when every task runs to completion where it is spawned, as in every backend now, so it returns `None` instead, and a program collects results after its `scope:`, when every task has sent them. A waiting `receive` can come with real threads.

197. **A lock's level is part of its type: `Lock[2]`, with a number as the type argument (`TypeExprKind::Number`, allowed nowhere else). `Lock.new()` makes a lock of the level its context expects, and plain `Lock` stays a lock without a level. After type checking (src/lock_order.rs), each body is walked in evaluation order following the levels held: taking a level-`n` lock while a lock of level `n` or higher may be held is V0157. Branches join with the union of what they hold; loop bodies are walked twice; a function's summary (the levels it may take, and those it may still hold at the end) is found by repeating the walk until it stops changing, and each call checks and adds it. A task starts holding nothing. Locks without a level are not followed.**
    Reason: the spec's "acquiring locks out of level order is a compile error". In the type, the level follows a lock through parameters and fields with no annotations beyond the signature, and passing a lock where one of another level is expected is a plain type mismatch, so the order rule needs only levels, not which lock is which. The union at joins can reject a program that releases a lock on every path but in a way the walk cannot see (a callee releasing its caller's lock); such code can release the lock where it was taken.

198. **The spec's `rand` and `clock` effects are two built-in functions: `random(lo, hi)`, an `i64` from `lo` up to but not including `hi` (traps unless `lo < hi`), and `now()`, milliseconds since 1970. Every backend draws from the same generator, splitmix64 over a 64-bit state that starts at the seed, with `lo + z % (hi - lo)` in wrapping arithmetic (veri-ast tast/outside.rs). A run's seed comes from `VERI_SEED`, else from the time; `VERI_CLOCK` makes `now()` a fake clock that starts there and adds one millisecond at each reading. `veri test`, the property tests, the golden tests and the differential test use seed 1 and a fake clock at 2026-01-01, and give compiled programs the same through the environment. `veri run --record` saves the seed and every clock reading, and `veri replay` gives them back. Contracts cannot use either; the prover knows a draw lies in its range and proves the range is not empty. Under the explorer both are local events, drawn from a generator the tasks share.**
    Reason: the spec's "repeatable runs": a fixed seed and a fake clock make a failing test fail every time, and one generator written five times keeps the differential test exact, which a platform generator would not. Environment variables reach compiled programs with no flags or code in them. Milliseconds as `i64` is the simplest clock that fits every target; a `Time` type can come with a standard library.

199. **`veri grammar --json-schema` prints a JSON Schema (draft 2020-12) of the syntax tree as JSON. It is written by hand in veri-grammar (src/schema.rs, schema/code.rs), one definition per AST type, following serde's layout: structs are objects without other keys, unit variants strings, other variants one-key objects, tuples arrays of fixed length, children nested as `{"expr": ...}`, `{"block": ...}`, `{"type": ...}`. Fields that are `Option` or have a serde default may be left out; the others are required. A test validates the tree of every program in the repository against the schema with a small validator for the keywords it uses, and checks that malformed trees are rejected. This settles decision 150.**
    Reason: an inference engine can constrain a model to valid trees only with an exact schema. Deriving it from the types would need a crate outside the allowed list; written by hand, the schema is held to the types by validating hundreds of real trees, which already caught a mismatch (`"Wildcard"` is a string, not an array).

200. **`s.byte(i)` reads the byte of a string at `i` as an `i64` from 0 to 255, and traps unless `0 <= i < s.len` ("byte 6 is out of bounds for a string of length 6"). The prover models it as an uninterpreted `str_byte` with that range, knows the bytes of string literals (the first 64), and proves the bounds.**
    Reason: a slice must end on a character boundary, so text functions (finding, splitting, trimming) cannot be written in Veri with slices alone. Byte access is the smallest primitive that makes them possible, and a match of a valid UTF-8 needle in a valid UTF-8 string always starts and ends on boundaries, so slicing there is safe. `s[i]` would read as a character in most languages, so the name says what it gives.

201. **The standard library is Veri source built into the compiler (crates/veri-std, `include_str!`). `use std.NAME` loads it from there whatever folder the program is in, as the file `std/NAME.vr`, so errors point into it; the name `std` is reserved for it. A module is held to every rule a program file is (format, grammar, no anti-slop warning, examples and property tests) by crates/veri-cli/tests/std.rs, and a module at `@level proved` must prove completely there. A build does not prove the library again: a program that uses `std.math` and has no `proved` code of its own builds without Z3, keeping the library's runtime checks unless `--proved` is given. `std.math` is at `@level proved`; `std.text` is at `checked`, since its slices land on character boundaries for reasons the prover does not model (V0301), though every other check in it proves.**
    Reason: a library in Veri works in every backend and under the prover with no new runtime code, and its contracts are checked and proved like any other code, as the spec asks ("the standard library is specified, not just documented"). The library's tests already found a weak spec: `sign`'s `ensures result * x >= 0` overflowed for the smallest `i64`.

202. **`std.collections` has `Map[K, V]` and `Set[T]` as plain generic structs over arrays, searched with `==`, in insertion order. `get` returns a copy (`Option[V]`), since a value holding an array has one owner; `get_or(key, default)` stands in for an `Option` default operator, which Veri does not have. To write that copy, `.clone()` is now allowed on a value of a type parameter (before any trait lookup), and in a concrete copy where the type turned out to be copied (`V = i64`) it is the value itself rather than the "`.clone()` does nothing" error, which still applies where the type is written out.**
    Reason: arrays searched with `==` work in every backend and under the prover with no new runtime code, and keep the order of a run the same everywhere. Lookup is linear; a hashed map needs a hash trait and is left for later. Generic code cannot know whether its type parameter is copied, so `.clone()` must be allowed there, and its copies must accept it.

203. **Views and styles may be declared in modules, as `pub view` and `pub style`, and are used through the module's alias: `parts.Counter(...)`, `style: parts.card`, `link "Help" to: parts.Help`. Like functions, they are keyed by qualified name (`widgets.parts.Counter`), and a module cannot name the main file's views. The theme stays one per program, in the main file; a `theme:` in a module is an error, and any module's styles may use `theme.name`. CSS classes replace the dots with `-` (`s-widgets-parts-card`), which no name can contain. The page still starts at the main file's `view App`.**
    Reason: a page of any size wants shared parts in their own files, and treating views exactly like functions (aliases, `pub`, qualified names) adds no new rule to learn. One theme per program keeps one place for the shared values, which is the point of a theme; a module's styles using it is what lets a shared part match the page it is on.

204. **The prover limits each Z3 check by work, not time: `(set-option :rlimit 15000000)`, with the wall-clock limit raised from 5 to 60 seconds as a backstop only.**
    Reason: with a time limit, a goal near the limit was proved on an idle machine and undecided on a busy one, so the same program could build at `@level proved` or not depending on the load. Z3's resource count is deterministic for a given Z3 version. Measured over the test suite: the hardest goal Z3 decides uses about 7.5 million units, and goals that ran into the 5 second limit had used 18 to 32 million, so 15 million keeps every decided goal with room to spare and gives up on the rest sooner than before.

205. **`unsafe:` is a block expression that must start with one or more `trusted ensures` lines about its value, `result`. It does not unlock any operation: every runtime check inside it stays, and so do its trusted lines, checked as assertions where the block ends ("trusted ensures of an `unsafe` block failed: ..."). What it changes is the proof: the prover does not read the block, but treats whatever it may change as unknown, its value as fresh, and its trusted lines as facts. Nothing leaves the block early (`return`, or `break`/`continue` to an outer loop, V0158), so the lines are always checked. `veri check --strength` does not mutate inside it. `veri trust file.vr [--json]` lists every block, with its function, whether that function is at `@level proved`, and its lines, and names the tools every program trusts.**
    Reason: the spec's `unsafe` exists for code the verifier "trusts but cannot check". Veri has no raw memory to unlock, so the honest meaning is a proof escape hatch, not a safety one: the code runs exactly as safely as any other, and only the proof rests on a stated promise that every run tests and one command lists. Without it, code the solver cannot follow (nonlinear loops, as in examples/isqrt.vr) could not reach `@level proved` at all. The trusted lines are themselves checked code, so their own arithmetic is proved safe in order: `0 <= result <= 1000` first lets `result * result` follow. Imported theorems and foreign functions, which the spec's trust report also lists, do not exist yet.

206. **Self-hosting starts with the lexer, in selfhost/lexer.vr, and each stage written in Veri must print exactly what its Rust stage prints, on every file in the repository (tests/golden, examples, selfhost, the standard library) that the Rust stage accepts. The Veri lexer reads its source on standard input as `Untrusted[Str]`, slices, compares and prints it, and reads it byte by byte: `s.byte(i)` is now allowed on untrusted text, since a byte is a number, as safe as what `to_i64()` gives. The test builds the lexer with the C backend once and runs it on each file; the interpreter runs it on three. Lexer errors are not reproduced yet: files with any are left out.**
    Reason: an exact match on a large corpus is the strongest cheap evidence that a rewrite is faithful, and the same printed formats (`veri tokens`, then `veri ast`) already exist as golden outputs. Starting with the lexer exercises structs with `&mut self` methods, arrays, recursion and byte-level string work at the scale of a real program, and the first run already matched on every file. Treating source text as untrusted needs no escape hatch: nothing in the lexer has to turn it into plain text.

207. **The parser in Veri builds a generic tree, `Node { kind, text, kids }`, one node per line of `veri ast`'s dump, rather than one type per kind of syntax. Types are kept as their written-out text. Parse errors are not reproduced: the parser keeps the first error, after which every token reads as Eof so every loop ends, and prints it instead of a tree. Expressions, statements and blocks are one module (syntax/code.vr, a little over 400 lines) because they contain each other and modules may not use each other in a cycle. A main file that starts with `module a.b` now finds the modules it uses from the folder its module path implies (two folders up for `a.b.c`), so a module can be checked and tested alone, as the test does for each module of selfhost/syntax.**
    Reason: the dump is the stage's contract with the Rust parser, and a tree whose nodes are dump lines reproduces it with no separate printer to get wrong; later stages can switch on `kind` as easily as on a variant. A kind-per-variant tree would need sum types with dozens of variants, each with their own printing, before the first comparison. Without error output to compare, keeping only the first error keeps every function free of `Result` plumbing (Veri has no `?`), and making tokens read as Eof after it is what guarantees the parser ends. The rule for a module as the main file was needed to run the examples of a module that uses others; before it, only modules that used nothing could be tested alone.

208. **The formatter in Veri works from the parser's generic tree, which now also keeps what layout needs: whether a blank line comes before a node, the comment that belongs to it (a statement's trailing comment, the comment after a block's or declaration's `:`, or a comment's own text, each as the formatter prints it), and the pieces a header is printed from (`parts`). The dump ignores them. Besides every file in the repository, the test feeds the formatter each file with its blank lines removed and with its line breaks doubled, and compares with the Rust formatter on those too.**
    Reason: these are exactly the facts the Rust AST keeps for the formatter (`blank_before`, `comment`, `header_comment`, the parameter list), so the two formatters decide from the same information. Most files in the repository are already canonical, so on them a formatter that copied its input would pass; removing and doubling blank lines changes every blank-line decision while keeping the file parseable, and makes the comparison test the rules rather than the input.

209. **The checker in Veri (selfhost/checker.vr, modules in selfhost/check) covers the core of the language, and says so: a file using anything beyond it prints `outside: ` and the feature (modules, traits, generics and generic `impl` blocks, views, units, attributes, tests, refinements, tasks, `unsafe:`, secrets, untrusted input, randomness, time, resource contracts). On every other file it must print what veri-check finds first, as its code and span (`V0103 120..131`), or `ok`; the test compares it with `veri_check::check` and requires at least 150 such files. Messages and hints are not compared. Types are text (`[i64]`, `Option[Str]`, `?` after an error, `!` for code that never finishes), and checked code is a generic `TNode` that the effect and ownership passes walk, as the Rust passes walk the typed AST. To give the checker its spans, the Veri parser now records each node's span and, in `info` nodes the dump does not print, the names and types of declarations with theirs; `veri ast --spans` prints each line's span, and the Veri parser is compared with that output.**
    Reason: an exact match of the first diagnostic, code and span, over the repository's golden error tests is strong evidence that the rules are the same, and leaves out text that would double the work without testing a rule. Covering the core first, with an explicit boundary, gives a checker that is right everywhere it claims to work, and the boundary moves outward one feature at a time with the same test. Text types compare and print directly, and the generic node keeps the passes as close to the Rust ones as the parser's tree is to the AST. Spans are part of what the parser produces, so they are tested where they are made, against the Rust parser, rather than only through the checker.

210. **Modules of one package may use each other in a cycle: `calc.sums` may use `calc.atoms` while `calc.atoms` uses `calc.sums`, for functions and for types. Packages still may not (V0128, "modules of different packages use each other in a cycle"). A module of the program that uses the main file's own `module` path means the main file, which used to be loaded a second time as a separate module, so that a module tested alone shares its types with the modules that use it back. This replaces the rule of decision 72.**
    Reason: decision 72 forbade cycles because declaration order between files would be ambiguous, but the checker now reads every module's types and functions before it checks any body, so order no longer matters; nothing else in the compiler depended on it (every backend, the prover and the tests ran a cyclic program unchanged). The rule forced code that recurses mutually into one file: the checker in Veri had its whole body checker in one module of over 900 lines, against the project's rule of files of about 400 lines; it is split now into check/code.vr, exprs.vr, calls.vr and flow.vr (and the parser's syntax/code.vr into code.vr and stmts.vr, which turned out not to need a cycle). Across packages a cycle would mean two packages that each depend on the other, so neither could be released first; there it stays an error.

211. **The backend in Veri (selfhost/compiler.vr, modules in selfhost/emit) writes C from the checker's tree, for the programs it covers, and is tested by running them: each program in tests/golden/run and examples that it compiles is built after the C runtime of crates/veri-codegen-c and must give exactly the interpreter's output, error output and exit code. It reads the file name on its first input line (trap messages name the file) and the source after it. It covers functions over `i64`, `i32`, `f64`, `bool`, `Str` and `()`, `&mut` locals, contracts and `old`, `if`, loops over ranges and conditions with invariants and `decreases`, printing and interpolation; anything else prints `outside: ` and what it is. The checker's tree now keeps what code needs: literal text, operators, text pieces of interpolations, and `Requires`, `Ensures`, `Old`, `Invariant` and `Decreases` nodes around contract conditions.**

212. **The backend in Veri lays values out exactly as crates/veri-codegen-c does (struct fields `f_name`, sums as a tag and a union of `v<tag>` structs, `Option` and `Result` as a tag beside their payloads, arrays as pointers to `{ptr, len, cap}`, distinct types as typedefs), so both backends share one C runtime and their output can be compared line by line. Types are named from the checker's text form (`[Option[i64]]` is `vt_arr_opt_i64__`). Every used type gets an equality function and a copy, even those the program never compares or copies: simpler than tracking uses, and `cc` drops the unused ones. The checker's tree records what code needs and the checker already knew: a variant's tag, a match arm's tag (-1 for `_`) and, for each local an arm binds, the field it reads.**

213. **The checker in Veri gives a refinement type's predicate a place among the functions (`where` of the type, `member` -2, at the predicate's span) rather than a separate list, so the effects pass, the ownership pass and the backend treat it as any other function: purity is the ordinary effect computation, and the backend's check is an ordinary call. An `unsafe:` block is lowered by the checker itself into what the Rust backends run (`let result = body`, asserts marked as trusted, `result`), so later passes and the backend need nothing new.**

214. **The stages in Veri get a whole program on standard input, as the Rust loader found it: a line `FILES n`, then for each file a header `PATH BASE LINES NAME ALIAS:INDEX...` and its lines (`veri_cli::program_bundle`). Veri has no file reading yet, and leaving module search, `std`, packages and cycles to the loader keeps one implementation of them; the stages in Veri only resolve names. Spans stay global, as in veri-check, so diagnostics sort the same way across files; the checker prints the span within its file and ` in NAME` for a module, which is what `veri check --json` shows. A one-file program is a bundle of one file, so every input takes the same path.**

215. **The bootstrap is tested as a fixed point rather than by comparing the Veri compiler's C with the Rust backend's C. The two backends lay values out the same way but differ in temporaries and names, and requiring the same text would freeze the Rust backend's choices into the Veri one. Instead: the Rust build of selfhost/compiler.vr compiles its own source; the compiler built from that C must write byte-identical C for its source again, and must build a working checker. Each program the Veri compiler builds is also run against the interpreter (decision 211), which ties its meaning to the language's.**
    Reason: the Rust backend's C text is an implementation detail with many arbitrary choices, so comparing behaviour is the right contract, and the differential test already holds the Rust backend to the same one. The runtime (checked arithmetic, traps, float formatting, printing) is a library both backends link against, like libc, not a stage of the compiler; sharing it keeps every message identical by construction. The output follows the Rust backend's shape (a body and a wrapper per function, a temporary per step that can trap, left-to-right order), which the first program compiled by it showed to be the natural one: its C was almost line for line the Rust backend's.

216. **In the checker written in Veri, a type parameter is the type text `$T`, and a generic type is declared under its open name `Pair[$A, $B]`.**
    Reason: that checker keeps types as text, so a marked parameter keeps substitution and unification plain string work with no ambiguity against a user type named `T`, and making the generic type itself the copy with open arguments mirrors veri-check, where the generic type is checked as `instantiate_type` with `Ty::Param` arguments. Copies are made by substitution rather than by resolving the declaration again, since every error of the fields was already reported once on the open form. Bodies stay aligned with functions by index (every later pass relies on it): a generic body is checked and dropped, and `check_instances` reorders bodies once the copies are checked.

217. **Macros are syntax-tree templates expanded by their own stage (crates/veri-macro) between the parser and the checker. `macro name(a, b) = expr` gives a value; `macro name(a, b):` and a block gives statements, spliced into the calling block, and is an error (V0160) as a value. A call is marked with `!` (`name!(x)`), so a reader always sees where code is generated. Parameters are replaced by the argument nodes, never text; names the body declares (`let`, loop and quantifier variables, `match` bindings) are renamed `name__N` in each copy; every other name means what it means at the call. Copied nodes get the call's span. Expansion repeats until no call is left and stops at 32 levels. `pub macro` makes a macro usable as `alias.name!(...)` from modules that `use` its module.**
    Reason: expanding before checking means every expansion is type-checked, proved and compiled like hand-written code, with no new rules in the checker, the prover or any backend. Tree substitution removes C's precedence bugs; renaming removes accidental capture without a full hygiene system; pointing errors at the call keeps them where the programmer (or model) can fix them. Free names resolve at the call, like C and unlike Rust's `$crate`: a `pub macro` should use only its arguments and what every caller can name, a limit documented rather than solved for now. Arguments are evaluated where they appear, so one used twice runs twice, as in Rust; binding them first would need block expressions, which Veri does not have. Repetition (`$(...)*`) and macros that run code at compile time are left for P8.2.

218. **Code macros (`macro fn name(a: Str) -> Str:`) work on source text: they get each argument as `veri fmt` prints it and give text that is parsed in the call's place. They run in the interpreter during expansion, at most a million steps, and are checked as one program per file together with the standard library modules the file uses; a `macro fn` whose types are not `Str` to `Str` is a helper. Their `examples:` run when they are checked.**
    Reason: text is a type every Veri program already handles, so code macros need no new type, no quoting syntax and no new code in the checker or the backends: the result goes through the parser and then the same copy, renaming and span rules as template macros, so it is checked and proved like hand-written code and errors point at the call. A tree type with `quote:` (P8.3) is the better long-term interface, and needs the parser as Veri code available at compile time; text first lets macros be written now. Running at most a million steps keeps compilation finite. Checking a file's macros apart from its other code avoids a cycle (the rest of the file may use the macros); allowing the standard library gives them string tools. Examples run at check time because no other command would run them: the macros are not part of the compiled program.

219. **The checker in Veri expands template macros itself (selfhost/check/expand.vr) on its value tree, recursively, where veri-macro loops over an arena: arguments are expanded first and then put in place, the copy is expanded one level deeper, and the bodies of macro definitions are expanded too and thrown away, because veri-macro's arena holds them and reports their errors. Code macros stay outside, since they need an interpreter written in Veri. For the comparison test, `program_bundle` gives the first expansion error as the expected result (`load::load_unexpanded` keeps the parsed program when only its macros fail).**
    Reason: a recursive walk is the natural form for a tree of values and gives the same expansions, spans and first error as the arena loop. Expanding the arguments before substituting them means an argument used twice is expanded once, so its errors are not reported twice. Comparing expansion errors as well as check errors covers every macro test with the same harness.

220. **In the checker in Veri, a trait bound's span is found in the function head's canonical text (`Node.parts[1]`, the name with its type parameters) and placed from the name's start; `@linear`/`@must_use` are kept as lists of type names (`Checker.linear`, `must_use`), and the ownership pass tracks live linear locals in its `Flow` beside the moved ones.**
    Reason: the parser in Veri keeps the head as text, and a checked file is canonical, so offsets in that text are offsets in the source; storing names, not type indexes, matches how the checker in Veri keys everything else (types are text), and copies of a generic linear type find their attribute through `stem_of`.

221. **The checker in Veri keeps a number with a unit as its canonical type text (`f64[m/s]`) and erases units from every type, node, local and signature once checking is done (`units.erase_all`), as veri-check does with `erase_units`, instead of teaching the backend to ignore them.**
    Reason: the parser already gives units in canonical form, so equal units are equal texts and the checker needs no new representation; erasing in one place keeps every backend rule that reads types (C names, printing, copies) unchanged.


222. **In the checker in Veri, each expression and click handler of a view becomes a body after the others, whose `sig` is -2 minus its index in `Checker.views` (which keeps its parameters' types and modes and its span), instead of a `Sig` among the functions. Styles compute the WCAG contrast with a fifth root by Newton's method, since Veri has no power function.**
    Reason: the passes after checking index bodies by function (effects, ownership, the backend), so a view's code must not take a function's place; a negative `sig` keeps it out of the backend and lets effects and ownership find what they need. Newton's method from above converges to full precision in a few steps for values in (0, 1], so the ratio matches the Rust checker's `powf` on every boundary the tests check (`#777` against `#767676` on white).

223. **Files, programs and the command line are four built-in functions with three effects: `program_args()` (`io`), `read_file` and `write_file` (`fs`), and `run_program(name, args, input)` (`proc`), which gives the built-in struct `Exit { code, out, err }` once the program has finished, or `Err` with a message when it cannot start. File contents and program output are `Untrusted[Str]`; command-line words are trusted `Str`; a path is a `Str` or a `SafePath`. Messages are `cannot VERB `WHAT`: REASON` with one of three fixed reasons.**
    Reason: these are what a toolchain written in Veri needs (read sources, write C, run `cc`, `z3` and `node`), and each is visible in signatures like `io`, so a package must be approved for them (`veri approve dep fs`). Splitting `fs` from `proc` lets a dependency read files without being allowed to start programs. One call that waits for the program and returns code, output and error output covers every use in the toolchain without processes as values. Output from outside stays untrusted so it cannot reach a path or a shell unchecked; the command line comes from whoever starts the program, as the program's own text does. The system's own error words differ between C, Node.js and Rust, so fixed reasons keep every backend's output identical, which the differential test requires. In WebAssembly the host builds the whole result in memory (the layout is documented in layout.rs), so the module needs no new runtime code.

224. **The first part of P7.9 is a driver in Veri, selfhost/veri.vr: `veri tokens|ast|fmt|check|build FILE` with every stage written in Veri, plus `veri bundle FILE`, which prints the program's files in the format the stage programs read, for the test that compares its loader with Rust's. It reads files and modules itself (selfhost/driver/load.vr follows load.rs: `use a.b` is `a/b.vr` from the folder the main file's `module` line implies, `std.x` from the standard library, cycles back to the main file), writes the C after the runtime and runs `cc`. A diagnostic is one line, `FILE:LINE:COLUMN: CODE`, because the checker in Veri gives codes and spans without messages; `check` has the format check but not yet the anti-slop rules, and packages (`veri.toml`) are not read yet. The C runtime and the standard library are Veri values in selfhost/driver/home.vr, generated by crates/veri-cli/tests/driver.rs, which fails while the file is out of date.**
    Reason: a driver that reads its own files is what turns the stage programs into a toolchain, and building itself is the test that it is one (the driver built by itself writes the same C, a fixed point). Generating home.vr keeps one source of truth for the runtime and std in the Rust crates, which the other backends also use, while the driver needs no files beside its executable; the test catches any drift. One-line diagnostics are honest about what the checker in Veri knows; messages and hints come with P7.9's later steps.

225. **`Str.join` on `[Untrusted[Str]]` gives `Untrusted[Str]`.**
    Reason: interpolation already turns untrusted parts into untrusted text, and without this a program that collects lines from outside must join them by repeated interpolation, which is quadratic: the driver writing 40,000 lines of C ran out of memory that way. The result stays untrusted, so the rule that text from outside is escaped or checked before use is unchanged.

226. **`eprint(x)` prints what `print` prints on the error output, and `exit(code)` ends the program with an exit code between 0 and 255 (a runtime check outside that range, proved like any other); both have the effect `io`. `exit` has type `Never`; output printed before it is kept.**
    Reason: a toolchain written in Veri must report errors the way every command-line tool does, on the error output with a nonzero exit code, which neither `print` nor a trap (always code 101 with a runtime-error message) can do. A range check rather than taking the code modulo 256 keeps `exit(256)` from quietly meaning success. `exit` is `io` rather than a new effect: it is visible outside the program, as output is, and a function that may end the program already has to say so in its signature. For the prover the path ends at `exit`, owing no `ensures`, because the function never returns there.

227. **The interpreter in Veri (selfhost/run) walks the checker's tree (`TNode`) as veri-interp walks the typed AST. A value is a sum type (`Num`, `Real`, `Flag`, `Text`, `Void`, `List`, `Fields`, `Tag`); arrays live in a heap of the machine (`List(id)`), so `&mut` and pushes reach the one array, and a `.clone()`, a slice or an argument copied in makes a new one. A runtime error prints the interpreter's message, location and exit code 101 and ends the program there (`exit(101)`); `return`, `break` and `continue` are a flag on the machine that each step checks.**
    Reason: walking the tree the compiler in Veri already emits from keeps one front end for both and lets the test compare them with the Rust interpreter on every program. Ending at a trap, rather than carrying it back through every call, is what every backend does and keeps each step short. The messages are the Rust interpreter's, which the C runtime already copies. What it does not run yet (tasks, `steps`, files and programs, the escapes `\0` and `\u{...}`, float literals that need more than one rounding to read) is named by run/outside.vr, as covers.vr does for the compiler, instead of running differently.

228. **A program built to C runs `main` on a thread with a 1 GiB stack (reserved, used as needed), and `veri build --target c --depth N` (1 to 1,000,000) lets its calls nest N deep instead of 10000.**
    Reason: an interpreter written in Veri makes several calls for each call of the program it runs, so a program that may nest 10000 deep needs its interpreter to nest far deeper; no fixed limit can serve both, and the limit cannot rise for every program without losing the same trap on every target. A build setting, not a source item, keeps the language unchanged: it changes only where the trap comes, like a bigger machine, and only for C, the target the toolchain in Veri is built for. The thread's stack is what makes a deep limit reachable: on the 8 MiB main stack the program would crash before the trap.

229. **In a test or a property test the interpreter in Veri stops instead of ending the program: a trap, `exit` or the end of the step budget sets the machine's flow to "stopped" with the reason, and every step returns at once. Property tests generate the same arguments as veri-interp, from the same xorshift generator seeded by FNV-1a of the function's name, computed on two 32-bit halves.**
    Reason: `veri test` must go on after a failing example, so a trap cannot end the driver; carrying the stop in the machine, like `return`, needs no new language feature. Each trap site returns right after it, so no step runs on a value a failed step left behind. Veri has no unsigned, wrapping or bitwise arithmetic, and adding it for one generator would add a second way to write arithmetic; two halves of 32 bits in `i64` give the same numbers, so the reports match veri-interp's line for line (a failing property names the same call). The calls `veri prove --save` keeps are not rerun yet: the driver cannot list a folder.

230. **The checker in Veri runs code macros in the interpreter in Veri, as veri-macro runs them in veri-interp: each module's `macro fn`s are checked as a program of their own with the standard library modules the module uses, their examples run, and each call runs on the canonical text of its arguments (the formatter in Veri's `expr`); the text it gives is parsed as the body of `fn veri_macro():` and copied in like a template macro's block.**
    Reason: with an interpreter in Veri the last feature outside the checker in Veri needs nothing new: the same front end checks the macro program, the same interpreter (in a stopping run with a step budget) runs it, and the same parser and copier put the result in place, so the toolchain in Veri accepts every program the Rust one does. Running the checker now has the effects of running code (`io`, `clock`, `rand`, `diverge`), which its signatures say; a run is quiet, so it prints nothing.

231. **The driver in Veri applies the anti-slop rules (selfhost/slop) as veri-slop does, on each file as written before macros are expanded, and only to a program with no other error; it skips `sketch` files, where Rust only warns.**
    Reason: without them the driver's `check` accepts dead code and stubs that `veri check` rejects, so the two would disagree on what a finished program is. The rules read the tree the parser in Veri makes, with the same scopes, roots and text tests as veri-slop, and the driver test now compares the driver's first diagnostic with Rust's anti-slop rules on. Warnings in `sketch` files change no exit code; the driver prints one-line errors only, so leaving them out loses nothing it could show yet.

232. **Macro copies are numbered by where their names first appear in the expanded file (`t__1` is the first copy whose names show), not by the order expansion made them; a copied `Some(x)`, `Ok(x)` or `Err(x)` binding is renamed in place (`Some(x__1)`).**
    Reason: Rust expands statement calls before value calls, and calls inside copies after the rest, over arenas where a copy shares its argument nodes; the expander in Veri works on trees, where arguments are copied, so it cannot make copies in the same order. Numbering after the fact by first appearance gives both the same names for the same program, and reads better in `veri expand`. The binding fix: these variants bind by position, so `Some(x: x__1)` (the named form copies used to write) was V0125; a user variant named `Some`, `Ok` or `Err` would get the positional form too, which is not worth a type lookup in the expander.

233. **The lexer and parser in Veri report syntax errors with the codes and spans of veri-lexer and veri-parser, but only the first of each: the parser still stops at its first error, and the driver reports the parse error when it comes before the line of the first lexer error, else that lexer error.**
    (Replaced by 255: the parser in Veri now recovers as Rust's does.) Reason: Rust's parser recovers and reports up to `MAX_ERRORS`, and leaves out parse errors on a line that has a lexer error; the driver prints one diagnostic per file, the first by place, so the first error of each stage and Rust's line rule give the same answer without porting recovery. A lexer error stops no token stream: the lexer skips what it cannot read, as Rust's does, so the parser goes on. A module that does not parse also gives V0128 at its start, as Rust's loader reports a module with no `module` line. Contract placement is checked once a block has parsed, with the block's context, as `check_contracts` is, so an error inside the block comes first.

234. **The loader in Veri reports what Rust's loader reports as diagnostics and goes on loading: V0128 at the path of a `use` whose module cannot be found (no file, not a module path, not in the standard library), V0128 at the start of a module file that does not start with its `module` line (also when it does not parse), V0102 at a second `use` of one alias; any of them stops the program before it is parsed.**
    Reason: these were one-line messages that stopped at the first, so the driver's `check` named a different first problem than `veri check` (and the driver test had to leave such files out). Going on after each error, as load.rs does, gives the same first diagnostic by place; the module's own syntax errors come after its V0128 at its start, so the loader need not report them.

235. **`veri explain` in the driver in Veri (driver/explain.vr) reads the syntax trees, not a typed tree: the checker's signatures give the functions, their order, owners and modes; contracts, loops, assertions and `trusted ensures` lines are read off each body's nodes with veri-explain's templates.**
    Reason: every template of veri-explain turns on the form of an expression (a comparison, a chain, `old`, `.len`, `result`), which the trees keep as written; only the list of functions and their `&mut` parameters needs the checker. Example lines are printed as veri-check keeps them: the whole statement (with the parentheses of a wrapped line) with runs of white space as one space, strings included, and only for functions whose head names match (`f`, `Type.f`), as in Rust.

236. **`veri context` in the driver in Veri (driver/context.vr) works on each file's items as written (parsed alone, not expanded), picks declarations as veri-context does, and prints the headers with the formatter in Veri: functions keep only their contract and `examples:` lines, and a header left with an empty block loses its `:`.**
    Reason: veri-context picks by the identifiers a declaration's source uses and prints through the canonical formatter; the trees in Veri keep every node the formatter needs, so the same picking over item nodes (an item is its `Attr`/`Pub` nodes and one declaration node; names come from its first `Name` info, so `Queue[T]` is `Queue`) gives the same text. Only a program that parses is needed, as in Rust.

237. **`veri grammar` in the driver in Veri (selfhost/grammar): the grammar is built by the same rules as veri-grammar (gbnf.vr: expressions and the GBNF printer; canon.vr, code.vr, views.vr: the rules), and `--check` runs an Earley recognizer (earley.vr) over flat arrays: productions are runs of one array of symbols (a rule its index, a character class `-1 - class`), each set finds its items again through a hash table of item keys, and the items waiting at a position for a rule are linked lists under the key `position * rules + rule`.**
    Reason: printing the rules gives exactly veri-grammar's GBNF, and the recognizer accepts and rejects the same texts at the same place as earley.rs because it adds the same items in the same order; Veri has no hash sets, and nested arrays would be copied on read, so the sets are numbers in arrays. Only the current and the next set are kept: completions read only the waiting lists of earlier positions. The module is `grammar.canon`, not `grammar.rules`, because the driver also uses `slop.rules`. (Building the driver with these modules found a bug in the checker in Veri: it read a `&T` parameter's first four characters to tell `&mut`, which fails for a one-letter type such as `&J`; it now checks the length first.) `--json-schema` builds the schema as JSON values (grammar/json.vr: objects keep their keys in order and print them sorted byte by byte, as serde_json's default maps do; grammar/schema.vr and shapes.vr: the definitions of schema.rs and schema/code.rs).

238. **Packages in the driver in Veri: driver/manifest.vr reads `veri.toml` as manifest.rs does (and rewrites it for `approve`), driver/packages.vr finds the packages and locates modules as packages.rs does, the loader keeps each file's package and refuses a `use` cycle across packages (V0128), manifest errors are V0146 in the manifests placed after the modules, and after checking each dependency's effects are compared with what its user allows (V0145). A path from a manifest is read through `packages.open`: its leading `..` parts go up from the main file's folder, and the rest must pass `SafePath.check`. `veri new` makes the folder with `mkdir -p` and tells an existing one by `test -e` (both through `run_program`).**
    Reason: the driver's `check` must find what `veri check` finds on package programs too, and the driver tests no longer leave out paths with "package" in them. Manifest paths are untrusted text; going up is the only thing a safe path cannot say, so it is done on the trusted folder, one `../` at a time. Veri has no call to make a folder or to ask whether a path exists, and the driver already runs `cc` through `run_program`.

239. **The interpreter in Veri runs tasks and `steps` as veri-interp does outside the explorer: a cell is a heap place holding one value (a lock holds whether it is held, a channel an array), a task runs to completion where it is spawned, the machine counts held locks for the spawn and lock traps, and `steps` is the calls and loop iterations started outside contracts since the current call began (`Machine.done`, `starts` by depth, `spec` while a contract is evaluated). Files and programs stay outside it.**
    Reason: these are the semantics every backend shares, so the same traps and counts come out. Files and programs cannot be run faithfully: the interpreter holds the program's text as `Untrusted[Str]`, and `run_program` takes `[Str]` arguments and paths are `Str` or `SafePath`; letting the interpreter hand untrusted text to the system would defeat the rule it is written under.

240. **`veri test` in the driver in Veri runs the calls saved in tests/found/NAME/ as veri-cli does: the file's `main` is replaced by the call (setup lines first, `let found = CALL` last), the result is formatted and checked without the anti-slop rules, and run quietly with a budget of a million calls and loop iterations; the folder is listed with `ls` and each name read through `SafePath.check`.**
    Reason: the same verdicts and lines as Rust's `veri test`. Veri has no call to list a folder, so the driver runs `ls`, whose output is text from outside: each file name is checked as a safe path before it is joined to the folder.

241. **`veri run --record` and `veri replay` in the driver in Veri write and read the traces Rust's do. The interpreter keeps a tape (run/tape.vr): what it printed, its error output, the input it read, and its clock readings; it draws random numbers from its own splitmix64 (run/word.vr, 64-bit words as two 32-bit halves) so that a replay can start from the trace's seed. A recording takes the seed from `VERI_SEED`, read with `printenv`, or draws one; it keeps each input line with a newline after it. A replay opens only programs in the trace's folder or below it.**
    Reason: a Veri program reads input a line at a time with `read_line`, which drops a `\r` before a newline and does not say whether the last line had one; so a recording of such input differs from Rust's by those bytes, and replays the same. A Veri program cannot read the environment, hence `printenv`. The program path in a trace is text from outside, so it goes through `SafePath.check` after its leading `../`; an absolute path is refused.

242. **`veri check --explore` in the driver in Veri runs orders as veri-interp's explorer does. The scheduler's state lives in the machine (`Machine.sched`), the heap with it, so cells persist across the steps of one order; each step resets the rest of the machine and reruns the task from its start, replaying its log, and stops at its next event with the machine's halt (reason 4), which every part of the interpreter already obeys. A cell is now a variant with tag -100 holding its heap place instead of an array value, so that copying a value (a spawn's frame, `.clone()`) shares its cells as Rust's `Rc` does.**
    Reason: one mechanism for stopping a run (the halt) instead of a new flow every statement would have to pass on; and with cells as arrays, the deep copies the explorer makes of a spawner's variables would have split shared cells.

243. **The JavaScript backend in Veri (selfhost/js) writes modules for the host and runtime of crates/veri-codegen-js, following the C backend in Veri's structure on its emitter state, and is tested by running, not by comparing text with Rust's output: each built program must print, fail and exit as the interpreter does, and the driver built to JavaScript must rebuild itself to the same module.**
    Reason: the values and runtime functions are the contract, as with the C backend in Veri; matching the Rust backend's text byte for byte (its function numbering, its constant order) would tie the two implementations together for no gain in behaviour. Sharing `Gen` with the C emitter keeps one notion of locals, temporaries, locations and contract text.

244. **The checker in Veri records the views as the web target needs them (`Checker.ui`, `Checker.css`) instead of the web emitter walking the syntax tree again.**
    Reason: the checker already resolves style and view names across modules, groups `elif`/`else` with their `if`, puts a `use`'s arguments in parameter order and makes one function per piece of code; walking the tree a second time in the emitter would have to repeat each of those steps in the same order, and a difference would point the page at the wrong function. A page from the driver in Veri is tested as Rust's: the head and style sheet must be equal byte for byte, and the test driver must draw both pages the same after every action; the script itself may differ, as with the JavaScript backend (decision 243).

245. **The prover in Veri asks Z3 one question per run: everything said so far (declarations and assertions, without the questions already answered), then `(push 1)`, the question and `(check-sat)`.**
    Reason: a program in Veri can run another program only to its end (`run_program`), so it cannot keep the conversation with one Z3 process that Rust keeps; the symbolic executor needs some answers before it goes on (which facts hold after a loop), so the questions cannot all be sent at once either. Replaying the earlier questions as well would match Rust's solver state more closely but costs time quadratic in the number of goals. The `(push 1)` keeps Z3 in the incremental mode Rust's session is in. Every goal is the same formula as Rust's, so the same goals are proved and the same are not; on a goal the solver finds hard, one session may give up (V0301) where the other finds a counterexample (V0300), so outside tests/golden/prove the test accepts either code for such a goal. Counterexamples are not shown yet: the driver prints the code and place of each unproved goal.

246. **Counterexamples in the prover in Veri are read by rerunning the last `sat` question with `(get-value ...)`.** (Superseded in part by 249: they now show every value.)
    Reason: `veri diff` reports an example input for each contract that got weaker or stronger, so the prover in Veri needs the values that break a goal. Since every question is a fresh Z3 run, the model is read by running the same input again with `(get-value (t1 t2 ...))` after `(check-sat)`; Z3 is deterministic, so this is the model of the answer that failed. Numbers, booleans, floats, strings (as a literal of the program they equal, else that many `a`s) and distinct types over them are shown as crates/veri-prove shows them; arrays, structs and sums are `?` for now, since diff questions are about scalar contracts in practice and the driver prints no counterexample for `veri prove`. Values may differ from Rust's on a goal where the two sessions' solver states differ; on tests/golden/diff they are the same.


247. **The WebAssembly backend in Veri (selfhost/wasm) writes the module as hex text, which the driver turns into bytes with `xxd -r -p`; the runtime's functions and data come from crates/veri-codegen-wasm as generated data in driver/home.vr (`runtime_prefix`: each function's types, locals and code as hex), and float literals are converted to their bits exactly with whole numbers (selfhost/wasm/decimal.vr). It is tested by running, as the JavaScript backend in Veri is (decision 243). The driver built to WebAssembly builds programs, but not itself: its heap never frees, and building the driver needs more than the 4 GiB a 32-bit memory can address.**
    Reason: a Veri `Str` is text, so it cannot hold a module's bytes, and the program has no other way to write bytes; `xxd` is part of every macOS and most Linux systems, as `cc` is. Writing the runtime again in Veri would give a second copy of the same functions to keep in step (as the C runtime is carried as text, not rewritten); its function indices (`wasm_helpers`) are the contract. Veri's own float parsing reads at most 15 digits exactly, while a literal such as `3.141592653589793` must become the nearest double, as the Rust backend's `str::parse` gives: dividing whole numbers in 24-bit limbs and rounding half to even gives exactly that. The Rust wasm backend has the same memory ceiling, so a fixed point is left to the C and JavaScript backends.

248. **Native code in Veri (selfhost/native) translates the module the WebAssembly backend in Veri builds, before encoding (`wasm.program.module_of`), as crates/veri-codegen-native does, and links it with the C runtime and host.c, carried in driver/home.vr (`native_host`), given to `cc` on its input. The driver asks `uname -m` and `uname -s` whether the machine is arm64 macOS or Linux.**
    Reason: one translation from the module keeps the native program computing exactly what the WebAssembly one does, as in Rust, and needs no second code generator. A Veri program cannot ask which machine it runs on, and `uname` answers on every system the target supports. Constants are decoded straight into 16-bit parts for `movz`/`movk` (a signed LEB number as bits, a float's eight bytes in pairs), so no i64 arithmetic can overflow on `i64::MIN`. Like the WebAssembly target, the native program addresses memory with 32-bit offsets, so the driver cannot build itself this way.

249. **`veri prove` in the driver in Veri gives Rust's diagnostics: each goal carries its message, the counterexample shows every kind of value (prove/values.vr, after crates/veri-prove's values.rs: arrays read from the heap at the start of the function, structs, sums, `Option`, `Result`, cells and locks), the values at the start of a loop iteration, and the call that replays it; the driver runs the call in the interpreter in Veri as `veri test` runs a saved one, and writes `--json` and `--save` as veri-cli does.**
    Reason: the diagnostics are the prover's interface, for people and for tools that read `--json`; with the same text a program can switch between the two toolchains without noticing. On tests/golden/prove the output is equal byte for byte (test `driver_proves_like_rust`), and `--save` leaves the same files (`driver_saves_found_calls_like_rust`). Elsewhere the solver may pick other values, since the driver asks a fresh Z3 per question while Rust keeps one session, so only the goals are compared there. JSON is written by hand in serde_json's pretty layout (driver/report.vr), as the trace writer does.

250. **`veri build --proved` and builds of `@level proved` code in the driver in Veri follow veri-cli: prove, refuse code at level proved with a check not proved, leave out the proved checks (driver/building.vr), on every target. A goal names its check as `KIND START END F` (`op`, `element`, `contract` or `refine`; the span of the node Rust's `Check` points at; the function the node is in), and each emitter asks `Gen.keeps` at the places Rust's backends ask `keeps`; prove/erase.vr applies veri-ast's rule for contract lines and refinements (no call, no print, every check inside left out).**
    Reason: Rust's `Check` holds a node of the typed AST, which the checker in Veri does not number; a span with the function it is in names the same node, since nodes in one function with the same span and kind come only from macros (expansions take the call's span). There the driver treats the copies as one check, left out only when every copy is proved, so it may leave out fewer and count fewer than Rust, never more; the test skips programs with macros. Elsewhere the counts and the programs match Rust on every golden run program and example, on all four targets.


251. **Code macros work on trees as `Syntax { kind: Str, text: Str, kids: [Syntax] }`, a built-in struct holding exactly the lines `veri ast` prints (kind the first word, text the rest, string pieces with Rust's quotes and escapes). `quote:` blocks are replaced by `Syntax(...)` constructions before anything else sees them (veri-macro src/quote.rs, selfhost check/quotes.vr), and a tree a macro gives is written out as source (veri-ast src/unparse.rs, selfhost check/unparse.vr) and parsed like text. `Syntax` and `quote:` may be used in any function, not only in `macro fn`. `quote` is a word only where a block expression may start, a `quote:` cannot hold another, and the grammar allows `{x}` in any expression.**
    Reason: the dump is already the tree's one printed form, written by both parsers and compared by the tests, so a value made from it needs no second description of the tree and is the same in Rust and in Veri. As an ordinary struct (recursive through an array, which every backend supports) it needs nothing new from the interpreters, the backends or the prover, so allowing it everywhere costs nothing. Writing a returned tree out and parsing it again reuses the parser's checks and error reporting instead of a reader for every kind of line. A name `quote` before a colon (`if not quote:`) must keep working, so the word is read as a block only at a statement's start or after `=`/`return`. Nested quotes would need their splices told apart; refusing them keeps the two implementations equal. Characters a Veri string cannot hold (`\0`, `\u{...}` in the dump) make a tree not code, in both. A grammar that only allowed `{x}` inside `quote:` blocks would need a second copy of every statement rule; it accepts a little more than the parser, which still refuses it.

252. **`veri fmt --from-json` in Veri prints the tree as rough source lines and lets the selfhost parser and formatter make the canonical text, instead of a second printer over JSON.**
    Reason: the formatter in Veri already prints every tree the parser makes exactly as veri-fmt does; a tree from `ast --json` is one the parser made, so printing each node on its own line with operands that are operations in parentheses (which the parser drops) and formatting the result gives Rust's file without duplicating the layout rules. A tree that does not print as canonical Veri fails as in Rust; a syntax error in the printed text is a one-line diagnostic, as every diagnostic of the driver.

253. **The driver in Veri carries Rust's words for every diagnostic, and its tests compare `check --json` exactly; after a syntax error only the first diagnostic is compared.**
    Reason: a diagnostic is data for the tools that read it, and its message and hint are part of that data, so the driver is not a replacement for `veri check --json` until they agree word for word. Copying the words into each site, rather than looking them up by code, keeps each message next to the check that makes it, as in Rust. veri-parser recovers after an error and reports more; the parser in Veri stops at the first (decision for P7.2), so the rest are not compared. Rust sorts the checker's and the parser's diagnostics by span but keeps the loader's (and the format and permission errors after checking) in the order found, so the driver sorts where Rust does and nowhere else.

254. **The driver draws diagnostics with its own port of the one-label paths of ariadne 0.6, rather than a renderer of its own design.**
    Reason: `veri check` in text is read by people and compared by tests, and Rust's layout comes from ariadne; matching it character for character means following ariadne's rules, quirks included (a tab is widened by its character index, not its column; the help margin is drawn for line 0; a span over several lines shows one `┆` line for all those between). Veri's reports always have one label, so only ariadne's paths for one inline or one multi-line label are ported, which keeps drawing.vr small. Characters are taken as one column wide (ariadne asks unicode-width); the programs in the repository hold only Latin letters, so a wide character is the one case drawn differently.

255. **The parser in Veri recovers from syntax errors exactly as veri-parser does, rather than in a way of its own.**
    Reason: a file written by a model often holds several slips, and one run that reports them all saves rounds; reporting the same ones as Rust keeps the two front ends interchangeable and testable against each other. So the recovery is Rust's: skip to the next line that starts at indentation 0 after the token where the error was found, drop the item that failed, stop at 20 errors, and leave out parse errors on a line a lexer error covers. Rust's order is kept as well (lexer errors first, then the parser's, not sorted by place), though sorted would read better, because a difference would show in every comparison; changing the order is a change to make in both at once.

256. **check/state.vr and syntax/lex.vr stay over the 400-line guideline.**
    Reason: their length is a type with its methods (`Checker`, `Lexer`), and Veri takes an `impl` block only in its type's module (`impl t.P:` is a syntax error), so the methods cannot move to a second file. Turning methods into free functions in another module, or moving the types, would change hundreds of call sites (`state.TNode` and `state.Checker` alone are written about 750 times) for no gain in reading. Other long files are split by topic as they grow.

257. **Proof export (P6.2) targets Lean 4 only, from the typed AST, for pure functions over integers and booleans.**
    Reason: Lean is the one proof assistant installed here, and one target done properly is worth more than three sketched; Rocq and Isabelle can follow the same shape (crates/veri-export writes text from templates, like veri-explain). The fragment is what has a plain meaning in Lean: `i64`, `i32`, `bool` and distinct types over them; `let`, `var`, assignment, `if`; `for cond:` loops with `decreases` and `for i in a..b:` loops; calls to other exported functions. Arrays, structs, `return`, `match`, recursion and effects are left out, each with its reason, for now. Integers are Lean's `Int`, `/` and `%` are `Int.tdiv` and `Int.tmod` (both round toward zero, as Veri does): the export says what a function computes when nothing overflows, and the absence of overflow stays Z3's proof alone. The file says so at its top.

258. **A loop becomes a recursive helper that stops where its measure would not go down, and its invariants a lemma proved by functional induction.**
    Reason: Lean needs every function to end, and the proof that a loop's `decreases` goes down is Z3's; so the helper checks `0 ≤ measure ∧ measure' < measure` before calling itself and returns the state otherwise, which makes it end by construction. In every run Veri's prover allows, that branch is never taken, so the helper computes what the loop computes. The lemma (`F_loopK_spec`) assumes what Veri's prover knows in the loop: the invariants, the range (`lo ≤ i ≤ hi`) and the `requires` about locals the loop only reads. For `for cond:`, it also concludes that the condition is false afterwards, which needs the stop branch to be impossible; Lean proves that from the invariant, as Z3 did.

259. **Each proof is a fixed tactic (`veri_close`, defined at the top of the file), and a proof Lean refuses becomes `sorry` and is reported, rather than failing the export.**
    Reason: the export cannot write proofs that need insight, and Veri's prover may prove things a fixed tactic cannot (the cube in tests/golden/certified/err_lean.vr). `veri_close` splits the `if`s and tries `omega`, then `simp_all` with lets unfolded, then facts that `omega` lacks: how `tdiv` and `tmod` make up a number and their bounds (added only when `omega` proves their condition, because every implication doubles `omega`'s case splits), squares, and the product of each two bounds in the hypotheses. Last comes `grind` with small thresholds, which knows rings; without the thresholds it searched for over ten minutes on a goal it could not prove, and Lean's heartbeat limit did not stop it. Each Lean run is also stopped after `VERI_LEAN_SECONDS` (600). The file always checks, and `veri export` says how many proofs Lean re-checked.

260. **`@level certified` is `proved` plus: every function without effects exports, and Lean re-checks every proof about it; a certified build without Lean fails.**
    Reason: SPEC.md defines certified as proofs re-checked by an independent kernel. Functions with effects (`main`, anything that prints) have no Lean meaning, so they are proved as at `proved`; demanding their export would make the level unusable for programs. A function the export leaves out, or whose proof Lean does not re-check, is V0303 (`not_certified`). The level is ordered above `proved`, so certified code calls only certified code (std is `proved`). The build checks the Lean in a temporary file and writes nothing next to the program; `veri export --lean` shows it. Code generation validation, the other half of SPEC's certified, is not done yet.

261. **The driver in Veri runs Lean through one `sh` script that makes a temporary folder, writes the export from its input, runs Lean and removes the folder.**
    Reason: Rust checks the export in its temporary directory, so a build or export leaves nothing but FILE.lean behind. In Veri a path read from a program is `Untrusted[Str]`, and `SafePath` refuses absolute paths, so taking the folder from `mktemp -d` and writing to it from Veri would need a way around the safe-path rule; the script keeps the file out of Veri entirely. It finds Lean as `lean_binary` does (`VERI_LEAN`, then `lean`, then `~/.elan/bin/lean`, each tried with `--version`). The driver has no time limit on Lean (`VERI_LEAN_SECONDS` is Rust's only).

262. **The Rust `veri` runs the driver in Veri when `VERI_DRIVER=veri`, building it from the repository's selfhost/ folder into a cache, rather than embedding the driver or shipping it prebuilt.**
    Reason: an environment variable switches every command at once, scripts and editors included, without a second spelling of each command. The driver's sources are found where this binary was built (`VERI_SELFHOST` overrides), since a binary built from the repo is the only kind there is for now; embedding the 200 files would need a build script to list them. The C the driver is built from depends on the sources and on the Rust compiler that writes it, so the cache key hashes both (the binary by size and modification time, which a rebuild changes, rather than reading 30 MB on every command). A build goes to a temporary name and is renamed, so two commands starting at once never run half a binary; drivers for older sources are deleted. Only the build announces itself, on the error output; afterwards output, input and exit code are the driver's own.

263. **The driver in Veri runs the C compiler named by `CC`, as the Rust `veri` does, through `sh`.**
    Reason: Veri has no way to read the environment, and adding one only for this would be a new effect; `sh -c 'exec "${CC:-cc}" "$@"'` gives the same behavior (the whole value is the program, as Rust's `Command::new` takes it). The self-build test uses it to skip the second compile of the driver: the fixed point is the C text, which it compares, and compiling identical C a second time took about 40 seconds of every test run.

264. **A large C program is compiled in parts at once; the C file written for the user stays one file.**
    Reason: `cc -O2` on the driver's 7.7 MB of C took about 40 seconds on one core, most of every build of the toolchain in Veri. The backend's layout already separates the runtime, types and prototypes from the function definitions, so the build splits the definitions into as many parts as there are processors (at most 16, about 5000 lines each), gives every part the shared head with the prototypes made external, compiles the parts side by side and links them: about 12 seconds. The runtime's state (step and depth counters, held locks, the random generator, the clock, the command line) is declared with `VERI_STATE`, which is `static` in a normal build and in a split build defined in the part with `main` and `extern` in the others, so there is one copy. Small programs (under 20000 function lines) and any C not laid out as expected compile as before, and if a part fails the whole file is compiled again so that the messages point into it. Splitting stops inlining across parts; the driver runs no slower measurably. The Veri emitter writes the same marker and blank lines as the Rust backend, and the driver in Veri splits the same way (driver/compiling.vr, one `sh` script with `awk` and background jobs).


265. **`decreases` at the start of a function body is a measure of the parameters it owns. The checker lowers each call the function makes of itself into `{ let n__next = arg; ...; assert 0 <= m(n__next) < m(n); f(n__next) }` (an `Assert` whose `TContract.recursion` names the function), so no backend, the prover and the Lean export need a new construct.**
    Reason: the spec promises termination of recursion by `decreases`, and Lean accepts a recursive definition only with a measure. Checking at each self-call keeps the language's rule that every contract also runs: a wrong measure traps (`decreases of `f` failed: ...`) where the call is made, the prover proves it as an assertion (with its own message), and `--proved` leaves it out. The arguments go into `let`s so that each is evaluated once and in order; that copy is why the measure may read only owned parameters (V0136 otherwise): a borrowed one cannot be put in a `let`. The copies are named `n__next`, which no source name can be in the same function (no shadowing), so the Lean `let`s cannot capture the parameter the measure also reads. Only calls of the function itself are checked; mutual recursion has no measure yet, and recursion without `decreases` is allowed as before (the call depth limit stops it at runtime) but is not exported. The export writes the call as `if h₀ : 0 ≤ m(args) ∧ m(args) < m(params) then f args else default`, adds `termination_by (m).toNat`, and proves each `ensures` by `fun_induction`, which gives the recursive calls' results as hypotheses: Lean proves `2 * sum_down(n) = n * (n + 1)` this way, not only bounds.

266. **Goals with the same place and message are one reported goal that carries every check it stands for (`Goal.also`); a build leaves all of them out when it is proved, and counts it once.**
    Reason: the measure is evaluated twice in a lowered call, on the copies and on the parameters, from the same source text; macro copies share spans too. The report merged such goals but kept only the first check, so the other one stayed in the build although the same proof covers it, and the driver in Veri, which names checks by span, counted them differently from Rust. Merging keeps the worst status, so a merged goal is proved only if every check in it is.
