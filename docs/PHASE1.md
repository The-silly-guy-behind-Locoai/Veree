# Phase 1 language summary and scope

Copied from the original build instructions. This is what phase 1 implements; docs/SPEC.md is the full long-term design.

## Language summary for phase 1

### Layout and basics

- Blocks use 4-space indentation. Tabs are an error. `#` starts a comment and `##` starts a doc comment.
- Everything is an expression. A block's last expression is its value.
- `let` binds an immutable value and `var` a mutable one. Assignment uses `=`, `+=`, `-=`, `*=`.
- Types: `i32`, `i64`, `f64`, `bool`, `Str`, the unit type `()`, arrays `[i32]`, structs, sum types, and the built-in sum types `Option[T]` and `Result[T, E]`. (User-defined generics and methods came later, in M7: see docs/DECISIONS.md 66–71.)
- Functions: `fn name(a: i32, b: i32) -> i32:`.
- Operators: `+ - * / %`, `== != < <= > >=`, `and or not`.
- Structs: `type Point:` followed by indented fields like `x: i32`. Create with named fields only: `Point(x: 1, y: 2)`. Read fields with `.`.
- Sum types: `type Shape = Circle(r: f64) or Rect(w: f64, h: f64)`. Use them with `match s:` and one `Name(fields): expr` arm per line. Patterns bind by field name. A `match` must cover every case, and `_` is not allowed on sum types defined in the same program.
- Arrays: literal `[1, 2, 3]`, indexing `xs[i]`, length `xs.len`.
- Strings: literals and interpolation only, as in `"Count: {n}"`. Builtin `print(x)`.

### One way to write it (enforced, like Go)

- `for` is the only loop: `for:` (forever), `for cond:`, `for x in xs:`, `for i in 0..n:`. There is no `while`.
- `if` / `elif` / `else` is the only conditional, and it is an expression.
- A block's last expression is its value. `return` is only for leaving early. `return x` as the last line of a block is an error whose hint says to remove `return`.
- `+` on `Str` is a type error. Build strings with interpolation.
- Structs and variants are created with named fields only.
- Errors are reported with `Result` values, never exceptions or sentinel values.
- `veree fmt` prints the only accepted layout and has no options. It also rewrites `x = x + e` to `x += e` and removes a final `return`. `veree check` fails on any file that is not formatted, with a hint to run `veree fmt`.

### Type safety in phase 1

- **Distinct types:** `type UserId = distinct i64` has the same layout as `i64` but never mixes with it or with other distinct types. Wrap with `UserId(n)`, unwrap with `id.raw`.
- **No implicit conversions:** `i32 + i64` is an error. `i64(x)` compiles only when no value can be lost. Narrowing uses `x.try_into[i32]()`, which returns `Option`. `bool` and numbers never convert to each other.
- **Must-use results:** an `Option` or `Result` used as a statement and then ignored is an error.
- **Runtime safety:** integer overflow, division by zero and out-of-bounds indexing stop the program with a clear error. They never give silent wrong values.

### Contracts

- `requires P` and `ensures P` are the first lines of a function body. `result` is the return value and `old(x)` is x on entry.
- `invariant P` and `decreases e` are the first lines of a loop body. There is at most one `decreases`.
- `assert P` is a statement.
- `forall i in a..b: P` and `exists i in a..b: P` are allowed inside contracts.
- In phase 1 all contracts are checked at runtime. Phase 2 proves them with Z3, so keep them in the AST.

### Example that must work

```veree
fn max_of(xs: [i32]) -> i32:
    requires xs.len > 0
    ensures forall j in 0..xs.len: result >= xs[j]
    var best = xs[0]
    for i in 1..xs.len:
        invariant forall j in 0..i: best >= xs[j]
        if xs[i] > best: best = xs[i]
    best
```

## Phase 1 scope

In: everything in the language summary, single-file programs, `veree fmt`, type checking, runtime contract checking, both backends.

Out for now (do not build): ownership and borrow checking, effects, refinement types, user-defined generics, traits, multiple modules, SMT proving, units of measure, state types, the other targets (WebAssembly, JavaScript, HTML/CSS, native), and the `view` layer. These are in Part 2 and in the long-term plan.

