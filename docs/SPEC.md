# Part 2: Language specification

Veree is a systems language with Python-style syntax, Rust-style ownership and a built-in proof checker. It compiles through one shared IR to C, WebAssembly, JavaScript, HTML/CSS and native machine code. Veree is a working name; source files use `.vr`.

## Overview and what "bug-free" means

Veree can prove that code does what its spec says. It cannot prove that the spec says what you meant. No language can, so Veree states its guarantees precisely instead of promising zero bugs.

| Guarantee | How Veree enforces it | Proof level needed |
| --- | --- | --- |
| No memory errors (use-after-free, double free, out-of-bounds, data races) | Ownership, exclusive mutable borrows, bounds refinements | All levels |
| No undefined behavior | Every operation is defined, trapped, or proven safe | All levels |
| No silent errors or hidden panics | Effects in signatures; unhandled `fail` is a compile error | checked and up |
| Functions meet their contracts | SMT solving, decision procedures, tactics | proved and up |
| Loops and recursion terminate | `decreases` measures | proved and up |
| The compiler did not break your proof | Proof export to an independent kernel, translation validation | certified |
| The spec matches your intent | Not provable. Reduced by `examples`, generated property tests and spec-diff review | n/a |

The remaining sources of bugs are named, not hidden: wrong specs, `unsafe` code, foreign code, the hardware, and the trusted kernel. Every package prints a trust report listing each one it depends on.

## Design principles

1. **One obvious way.** Formatting is part of the grammar. There is one way to write a loop, one way to handle errors, one style. As in Go, the compiler enforces this; it is not a style guide.
2. **Safe by default, fast by default.** No garbage collector, no hidden allocation, no hidden copies.
3. **Proof is graduated.** You choose how much to prove per module, from runtime-checked sketches to machine-checked proofs.
4. **Specs read like code.** Contracts use the same expression language as the body, placed right under the signature.
5. **Nothing important is implicit.** Effects, allocation, failure and unsafe code appear in signatures and in the trust report.
6. **Machine-first diagnostics.** Every error is structured data with a counterexample and fix candidates. Humans get the same data pretty-printed.
7. **Small trusted core.** The proof kernel is small enough to audit and to re-check with Lean or Rocq.

Veree borrows deliberately: ownership from Rust, second-class references from Hylo, contracts from Dafny and Verus, refinement types from Liquid Haskell and F\*, effects from Koka, and tactics from Lean.

## Syntax

Veree reads like Python: indentation for blocks, a colon ends each block header, no braces and no semicolons. Python-like surface syntax also means AI models start with strong priors for it.

### Lexical rules

- Indentation is exactly 4 spaces. Tabs are a syntax error.
- Comments start with `#`. Doc comments start with `##` and attach to the next item.
- Identifiers are `snake_case` for values and functions, `PascalCase` for types. The parser rejects other casings.
- Everything is an expression. The last expression in a block is its value.
- The formatter puts a one-expression block on the header line when it fits in 80 columns: `if x < 0: -x`.

### Keywords (34)

`fn type trait impl module use pub let var if elif else match for in return break continue and or not is requires ensures invariant decreases lemma law ghost by test assert unsafe view`

Contextual keywords, reserved only inside contracts, views and type declarations: `result old forall exists implies examples state style trusted distinct unit stack steps`.

### A short tour

```veree
## Clamp x into the range lo..=hi.
fn clamp(x: i64, lo: i64, hi: i64) -> i64:
    requires lo <= hi
    ensures lo <= result <= hi
    if x < lo: lo
    elif x > hi: hi
    else: x

type Point:
    x: i32
    y: i32

type Shape = Circle(r: f64) or Rect(w: f64, h: f64)

fn area(s: Shape) -> f64:
    match s:
        Circle(r): 3.14159 * r * r
        Rect(w, h): w * h

# Effects come after `!`. This function does I/O and can fail.
pub fn load(path: Str) -> Config ! io, fail[ConfigError]:
    let text = fs.read_text(path)?
    parse_config(text)?
```

The rules that matter most:

- `let` binds an immutable value; `var` binds a mutable one.
- Generics use square brackets: `List[T]`, `Map[K, V]`.
- `?` propagates a failure to the caller. It only compiles if the caller declares that `fail` effect.
- Contract clauses (`requires`, `ensures`, `invariant`, `decreases`) are the first lines of a block, before any statement.
- Method calls auto-borrow: `r.push(1)` means `push(&mut r, 1)`.

## One way to write it

Like Go, Veree gives each job exactly one way to write it. Code that means the same thing looks the same, whether a person or a model wrote it. The compiler and formatter enforce this; there is no style guide to follow.

### How it is enforced

1. **The grammar has one construct per job.** One loop keyword, one conditional, one error path. The other forms do not parse.
2. **One layout.** `veree fmt` prints the only accepted layout and has no options or config file. At `checked` level and above, code that is not formatted fails to compile; `veree fmt` fixes it.
3. **Rewrites for the same meaning.** Where two spellings mean the same thing, such as `x = x + 1` and `x += 1`, the formatter rewrites the other one into the canonical form.
4. **One library function per job.** The standard library has one sort, one general-purpose map, and one way to read a file.

### The one way for each job

| Job | The one way | Not in Veree |
| --- | --- | --- |
| Loop | `for`, in four forms: `for:` (forever), `for cond:`, `for x in xs:`, `for i in 0..n:` | `while`, `do-while`, `loop` |
| Choose a value by condition | `if` / `elif` / `else` as an expression | Ternary `?:` |
| Branch on a value’s shape | `match`, which must cover every case | Chains of `is` tests on one value (rewritten to `match`) |
| Return a value | The block’s last expression; `return` only to exit early | `return x` as a block’s last line (removed by the formatter) |
| Report an error | The `fail[E]` effect, with `?` or `match` | Exceptions, error codes, sentinel values such as -1 |
| Represent a missing value | `Option[T]` | Null, nil, empty-string markers |
| Build a string | Interpolation `"Count: {n}"`, or `Str.join` for a list | `+` on strings, format functions |
| Update a variable | `x += 1` | `x = x + 1` (rewritten), `x++` |
| Create a struct or variant | Named fields: `Point(x: 1, y: 2)` | Positional arguments, default field values |
| Share behavior | Traits | Inheritance, function overloading, default arguments |
| Pass behavior to a function | A function value: a named `fn`, or a one-line lambda `fn(x: i64) -> i64: x + k` | Multi-line lambdas, closures that capture by reference |
| Import | `use net.http`, one per line, sorted by the formatter | Wildcard imports, renaming (except to resolve a name clash) |
| Layout and naming | Whatever `veree fmt` prints | Style options, formatter config |
| State and prove a property | `ensures` under the signature; a `by` block only if the solver fails | A `by` block the solver did not need (error), `assume` |

### Proofs follow the same rule

A property has one place: an `ensures` line under the signature. If automation proves it, adding a `by` block is a compile error, because a proof the solver did not need is noise. Two people who state the same property write the same spec text.

### What the rule does not cover

The rule removes different spellings of the same program. It does not stop you from choosing a different algorithm: a hand-written bubble sort and `std.sort` are different programs, and both are allowed.

## Type system

Veree's types carry three things: what a value is, who owns it, and what facts are known about it.

### Primitive types

`i8` to `i128`, `u8` to `u128`, `isize`, `usize`, `f32`, `f64`, `bool`, `char`, `Str` (UTF-8), `Array[T, n]` (fixed size), slices `[T]`.

Integer overflow is never silent. Plain `+` must be proven not to overflow, or it traps at runtime in lower proof levels. Wrapping and checked math are explicit: `a +% b` wraps, `a +? b` returns an `Option`.

Bit operations are methods of `i32` and `i64`: `a.bit_and(b)`, `a.bit_or(b)`, `a.bit_xor(b)`, `a.bit_not()`, `a.shift_left(n)` (bits pushed out are dropped), `a.shift_right(n)` (keeps the sign), `a.shift_right_zeros(n)` and `a.count_ones()`. A shift by less than 0 or by the width of the type or more traps.

### Refinement types

A refinement attaches a fact to a type. The verifier proves it wherever a value is created.

```veree
type Percent = u8 where self <= 100
type NonEmpty[T] = List[T] where self.len > 0

fn head[T](xs: &NonEmpty[T]) -> &T:
    xs[0]          # no bounds check: len > 0 is known
```

A refined value changes only where its type can be checked: `p = e` and `p += e` check the new value, `&mut p` is lent only to a parameter of the same type, and an array of a refinement type changes as a whole (change a copy, then assign it).

Types may mention values (`Array[T, n]`, `Ring[T, cap]`), which gives most of the power of dependent types without the full complexity.

### Effects

A function with no `!` clause is pure. Effects are inferred inside a module and must be written on `pub` functions.

| Effect | Meaning |
| --- | --- |
| `io` | Reads or writes the outside world |
| `alloc` | Allocates heap memory |
| `fail[E]` | Can return error `E` through `?` |
| `panic` | Can abort; banned at `proved` level unless declared |
| `async` | Can suspend |
| `diverge` | May not terminate (servers, event loops) |
| `dom`, `fs`, `net` | Platform capabilities, checked against the build target |
| `unsafe` | Contains code the verifier trusts but cannot check |

Two more effects keep runs repeatable: `rand` for random numbers and `clock` for the current time. Tests get a fixed seed and a fake clock by default.

A toolchain written in Veree reads and writes files and runs other programs (`cc`, `z3`, `node`), each through a built-in function with its own effect:

| Function | Gives | Effect |
| --- | --- | --- |
| `program_args()` | `[Str]`, the words after the program on its command line | `io` |
| `read_file(path)` | `Result[Untrusted[Str], Str]`: the file's text, or a message | `fs` |
| `write_file(path, text)` | `Result[(), Str]` | `fs` |
| `run_program(name, args, input)` | `Result[Exit, Str]`: `Exit { code, out, err }` once the program has finished (a program ended by signal `n` has code `128 + n`), or a message when it cannot start | `proc` |
| `exchange(address, data)` | `Result[Untrusted[Str], Str]`: connects to `host:port`, sends, and gives what comes back until the other side closes | `net` |
| `exchange_tls(address, data)` | the same over TLS; the certificate must be valid for the host and trusted by the system | `net` |
| `open_port(address)` | `Result[i64, Str]`: listens there; the port's number | `net` |
| `open_port_tls(address, certificate, key)` | the same over TLS; the certificate and its key are the text of PEM files | `net` |
| `next_request(port)` | `Result[i64, Str]`: waits for a whole HTTP request; its connection's number | `net` |
| `read_request(conn)` | `Untrusted[Str]`: the request | `net` |
| `send_reply(conn, text)` | `Result[(), Str]`: answers, and closes the connection | `net` |
| `eprint(x)` | `()`: prints what `print` prints, on the error output | `io` |
| `exit(code)` | never returns: ends the program with `code`, which must be between 0 and 255 (a runtime check, proved by `veree prove`) | `io` |

A path is a `Str` or a `SafePath`: text from outside, including what a file or program gave, is checked with `SafePath.check` first. Messages are `cannot read `PATH`: not found` (or `permission denied`, or `failed`), the same from every backend.

### Traits with laws

Traits can state laws. At `proved` level every `impl` must prove them.

```veree
trait Monoid:
    fn empty() -> Self
    fn combine(a: Self, b: Self) -> Self
    law assoc(a: Self, b: Self, c: Self):
        combine(combine(a, b), c) == combine(a, combine(b, c))
```

Built-in types get their methods the same way: `impl Monoid for i64:` (also `i32`, `f64`, `bool` and `Str`) lets `fold[T: Monoid]` take an `[i64]`. A built-in type has no `impl i64:` block of its own, and a trait implemented for one cannot name a function after one of its built-in methods (`clone`, `to_i64`, `near`, `ct_eq`, `byte`, `try_into`).

Generics are monomorphized, so trait calls cost nothing at runtime. `ghost` values and functions exist only for proofs and are erased before code generation.

## More type safety

These features stop whole classes of bugs at compile time. Almost all of them cost nothing at runtime, because the extra type information is erased before code generation.

| Bug | Feature that blocks it |
| --- | --- |
| Passing a user ID where an order ID is expected | Distinct types |
| Adding meters to seconds, or dollars to euros | Units of measure |
| Losing data in a number conversion | No implicit conversions |
| NaN silently breaking a comparison or sort | Checked floats |
| Sending on a closed connection | State types |
| Forgetting to commit a transaction or check a result | Must-use and linear types |
| SQL, HTML or shell injection | `Untrusted[T]` and safe string types |
| Leaking a key through timing or logs | `Secret[T]` |
| A hot path that allocates or recurses too deep | Resource contracts |
| A new enum variant that some `match` silently ignores | No `_` on your own sum types |

### Distinct types

A distinct type has the same memory layout as its base type but never mixes with it.

```veree
type UserId = distinct u64
type OrderId = distinct u64

fn cancel(order: OrderId) -> () ! io:
    db.delete_order(order)

cancel(user.id)    # compile error: expected OrderId, found UserId
```

Converting is always written out: `OrderId(n)` to wrap and `order.raw` to unwrap.

### Units of measure

Numbers can carry units. SI units are built in; you declare others with `type usd = unit`.

```veree
let d: f64[m] = 120.0
let t: f64[s] = 9.5
let v = d / t         # type is f64[m/s]
let bad = d + t       # compile error: cannot add m and s
```

Unit conversion is explicit, as in `d.to[ft]()`. Money uses `Decimal[usd]`, never floats.

### No implicit conversions

- Numbers never convert on their own. `i32 + i64` is a compile error.
- `i64(x)` compiles only when no value can be lost, such as from `i32` to `i64`.
- Narrowing uses `x.try_into[i8]()`, which returns `Option`, or `x.wrap_into[i8]()` when wrapping is intended.
- `bool` is never a number, and numbers are never `bool`.

### Checked floats

- `==` on floats is a compile error. Use `a.near(b, tolerance)`.
- `<`, `>`, `min` and sorting need `Finite[f64]`, a refinement that rules out NaN and infinity. The verifier proves it, or a runtime check creates it.
- Sorting plain floats uses `total_cmp`, which gives NaN a fixed place.

### State types

A type can track what state a value is in. An operation that is only valid in one state takes that state in its signature. Signatures are shown without bodies.

```veree
type Conn[s: Closed or Open]:
    fd: i32

fn connect(addr: Str) -> Conn[Open] ! net, fail[NetError]
fn send(c: &mut Conn[Open], data: &[u8]) ! net, fail[NetError]
fn close(c: Conn[Open]) -> Conn[Closed] ! net
```

`close` takes ownership of the open connection, so calling `send` after `close` does not compile. This fits protocols, files, devices and any workflow with fixed steps.

### Must-use and linear types

- `Result`, `Option` and any type marked `@must_use` must be used. Ignoring one is a compile error.
- A type marked `@linear` must be consumed exactly once. A `Transaction` must end in `commit` or `rollback`; letting it go out of scope is a compile error.

### Untrusted input

Data from `io`, `net` and `fs` arrives as `Untrusted[T]`. SQL, HTML, shell commands and file paths take safe types (`Sql`, `Html`, `ShellArg`, `SafePath`), and the only way to build one from untrusted data is through an escaping or validating function. Injection bugs become type errors. Text built from untrusted text, by interpolation or `Str.join`, is untrusted too, and so is what `Str.from_bytes` makes of bytes. The `view` layer escapes text automatically.

Text with a value of a safe type in it is of that type, since the rest is the program's own text: `"<li>{Html.escape(name)}</li>"` is `Html`, and `Str.join` of `Html` parts is `Html`. Text from outside, or a value of another safe type, is an error there. `.raw` gives the text of a safe type, for printing or sending, and that text is untrusted again: escaped for a page, it is not safe in a query. `Sql.quote` and `ShellArg.quote` write their own quotes, so a value between quotes (`'{Sql.quote(x)}'`) is an error.

What the types do not see is where in a page or command the text stands. `Html.escape` makes text safe between tags and in a quoted attribute, but not inside `<script>`, and not as a link's address, which could start with `javascript:`. `ShellArg.quote` gives one word, which a program can still read as an option when it starts with `-`. `SafePath.check` looks at the path's text and not at links on the disk. A quote is seen only within one text: a query put together from pieces, one of which ends inside a quote the program opened (`Sql("a = '")`), is not checked for that. In SQL, prefer `?` with values (`std.sql`).

### Secret values

A `Secret[T]` cannot be used in a branch condition, an index, a loop bound, `print`, or a log. Comparison uses `a.ct_eq(b)`, which runs in constant time. Its memory is wiped when it is dropped.

### Resource contracts

Contracts can limit what a function uses, not just what it returns.

```veree
fn hash(data: &[u8]) -> u64:
    ensures alloc 0
    ensures stack <= 256
    ensures steps <= 4 * data.len
```

`alloc 0` means no heap allocation. `stack` is in bytes, of a call in native code. `steps` counts loop iterations and calls, which gives a provable bound on running time.

### Function values

A function can be a value. A lambda, `fn(x: i64) -> i64: x * k`, has typed parameters, an optional result type (none means `()`) and a body that is one expression on the same line; for anything longer, declare a named `fn` and use its name as the value. Its type is written `fn(i64) -> i64`, or `fn(Str)` when it gives `()`. A local of function type is called like a function: `f(3)`.

- A lambda copies the values it uses from around it when it is made, so it never sees later changes and never borrows. It may copy only values that are copied anyway (no arrays, nothing `@linear` or `@must_use`); pass anything else as a parameter.
- Function values are pure: neither a lambda's body nor a function named as a value may have effects, `diverge` included. Code with effects calls functions directly.
- A generic function, or one that borrows a parameter, cannot be a value; wrap a call in a lambda instead. Function values cannot be compared with `==`, and contracts cannot make them.
- Arguments of a call of a function value move, as they do into an owning parameter.
- A call of a value does not show which function runs, so a named function with a `requires` is proved to accept all arguments of its types where it is made a value. Put what it needs in the types of its parameters (`b: Divisor`).

Function values compile to plain data: each function type is a sum type with one variant per lambda and named function used at that type (holding what the lambda copied), and a call of a value is a `match` on it. So every backend, the prover and the explorer handle them with no new construct, and a closure costs no allocation unless it copies another function value.

### Smaller rules

- A `match` on a sum type from your own package cannot use a `_` catch-all arm at `checked` level and above. Adding a variant then breaks every `match` that needs updating.
- A name cannot be declared again in an inner scope (no shadowing).
- `==` only compares values of the same type.

## Memory model and safety

Veree keeps Rust's safety without Rust's lifetime annotations. It does this by making references second-class: a borrow can be passed into a function, but it cannot be stored in a struct.

### Ownership

- Every value has one owner. Assignment moves it. Small plain types (`i32`, `bool`, `Point` of plain fields) are `Copy`.
- Values are destroyed when their owner goes out of scope. Destruction order is fixed and documented.
- Copies of large values are never implicit. Write `.clone()`.

### Borrows

- `&x` is a shared borrow and `&mut x` is an exclusive borrow. Only one `&mut` to a value can exist at a time.
- Borrows cannot be stored in fields or outlive the call they are passed to. This removes the need for lifetime parameters.
- A function may return a borrow into one of its arguments. With one borrowed argument this is automatic. With several, name the source: `fn pick(a: &T, b: &T) -> &T from a`.
- Graphs, trees with parent links and caches use owned handles: `Box[T]`, `Rc[T]`, or an `Arena[T]` with typed indices.

### How each class of bug is prevented

| Bug class | Prevention |
| --- | --- |
| Use-after-free, double free | Ownership and move tracking |
| Dangling reference | Borrows cannot escape their scope |
| Out-of-bounds access | Index must be proven in range, or use `xs.get(i)` which returns `Option` |
| Null dereference | No null; `Option[T]` only |
| Data race | `&mut` is exclusive; threads need `Send` and `Share` traits |
| Integer overflow | Proven absent, trapped, or explicit wrapping |
| Uninitialized memory | All values initialized; `MaybeUninit` only inside `unsafe` |
| Leaked resources | Owned handles close on drop; `Rc` cycles flagged by a lint |

### Concurrency

Concurrency is structured. `spawn` only works inside a `scope:` block, and the block waits for all its tasks. Tasks can borrow from the enclosing scope because they cannot outlive it. Locks can carry a level number; acquiring locks out of level order is a compile error, which rules out a common class of deadlocks.

### Unsafe code

`unsafe` blocks are allowed, but each one needs a `trusted` contract that says what must hold. Example: `trusted ensures result.len == n`. The verifier assumes the contract, and the trust report lists the block. Code at `certified` level cannot depend on an `unsafe` block unless a reviewer signs it in the package manifest.

### C libraries

An `extern "name":` block declares functions of a C library, with `requires` (proved at each call) and `trusted` lines about the result (assumed by the prover, checked at runtime). They have the effect `ffi` unless they are declared `pure fn`. Pointers are opaque linear types that only extern functions make and take. Only the C target builds such programs. What the library does with memory is trusted: if it takes a length, write a `requires` that ties the length to the array or text, since nothing else will.

## Specs and proofs

Proofs in Veree are mostly automatic. You write contracts; the compiler turns them into proof goals and sends them to solvers. You only write proof steps when automation fails.

### Proof levels

Each module declares a level with `@level` on its first line. The package manifest sets a minimum.

| Level | Checked at compile time | Left as runtime checks | Use it for |
| --- | --- | --- | --- |
| `sketch` | Types, ownership, effects | Contracts, bounds, overflow (trap on failure) | Prototypes, scripts |
| `checked` | Above, plus no undeclared panics; every `pub fn` has a spec or `examples` | Contracts in debug builds; property tests generated from contracts | Most application code |
| `proved` | All contracts, bounds, overflow and termination | None; checks are erased | Libraries, kernels, money, parsers |
| `certified` | Above, plus proofs re-checked by an independent kernel and code generation validated | None | Crypto, safety-critical code |

Modules can only call modules at the same level or higher, unless the call is wrapped in a runtime-checked `assume_contract` boundary.

### Contract language

- `requires P`: the caller must prove P.
- `ensures P`: the function guarantees P. `result` is the return value; `old(x)` is x on entry (of an array, a copy).
- `invariant P`: holds on every loop iteration, or for every value of a type. Some facts need none: how far a counter gets that a pass changes only by written numbers (`n += 1`), and that arrays keep their length in a loop that only replaces elements.
- `decreases e`: a measure that shrinks each iteration or recursive call, proving termination. On a function it is written after `ensures`, reads only parameters the function owns, and is checked at every call the function makes of itself. A loop or a function has one.
- `forall i in 0..n: P` and `exists i in 0..n: P`: bounded quantifiers. Unbounded ones are allowed only in `ghost` code.
- `examples:` concrete input/output pairs. They run as tests and are checked against the spec, which catches specs that are wrong.

```veree
fn find(xs: &[i32], key: i32) -> Option[usize]:
    requires sorted(xs)
    ensures match result:
        Some(i): xs[i] == key
        None: key not in xs
    examples:
        find([1, 3, 5], 3) == Some(1)
        find([1, 3, 5], 4) == None
    var lo = 0
    var hi = xs.len
    for lo < hi:
        invariant 0 <= lo <= hi <= xs.len
        invariant key not in xs[..lo] and key not in xs[hi..]
        decreases hi - lo
        let mid = lo + (hi - lo) / 2
        if xs[mid] < key: lo = mid + 1
        elif xs[mid] > key: hi = mid
        else: return Some(mid)
    None
```

### How goals get proven

1. **Inference.** Types, refinements and simple facts flow forward through the code.
2. **Built-in decision procedures.** Linear arithmetic, bit-vectors, arrays and sequences are solved directly.
3. **SMT solvers.** Remaining goals go to Z3 or cvc5 with a time limit. Successful results are cached by a hash of the goal, so builds are repeatable.
4. **Tactics.** If a goal fails, you add a `by` block with Lean-style tactics: `by induction xs; simp [rev_append]; omega`.
5. **AI provers.** Any external tool, including a language model, may propose a proof. Its output must be a tactic script or proof term that the kernel checks. A prover is never trusted on its word.

```veree
lemma rev_rev[T](xs: List[T]):
    ensures rev(rev(xs)) == xs
    by induction xs; simp [rev_append]
```

### Bridge to Lean, Rocq and Isabelle

The kernel checks **Veree Core**, a small type theory close to Lean 4's. That closeness makes export direct.

| Direction | Lean 4 | Rocq | Isabelle/HOL |
| --- | --- | --- | --- |
| Export statements and proofs | Full | Full | Only the non-dependent fragment |
| Import a proven theorem | `use lean <Module>.<theorem>` | `use rocq <Module>.<theorem>` | `use isabelle <Theory>.<theorem>` |
| Trust status of an import | Re-checked if the proof term is exported, else listed as an axiom | Same | Listed as an axiom |

This lets Veree reuse large math libraries such as Mathlib instead of re-proving them, while keeping a clear record of what was trusted.

### Catching weak specs

A proof only shows that code matches its spec, so Veree also tests the specs themselves. Three tools do this.

**Spec strength check.** `veree check --strength` makes small changes to the code: flipping a comparison, shifting a bound by one, swapping branches, deleting a statement, or returning a constant. It then re-verifies each changed version. If a broken version still passes every proof, the spec is too weak, and the report shows the change that slipped through.

```
$ veree check --strength clamp.vr
SURVIVED  clamp.vr:5  `if x < lo: lo` changed to `if x < lo: hi`
  All proofs still pass. The spec never says what clamp returns when x < lo.
  Suggested: ensures x < lo implies result == lo
```

Some changes do not alter behavior at all. A developer marks those once in the package’s review file, and they are not reported again. At `proved` level, CI can require zero surviving changes for every `pub fn`.

**`veree explain`.** It turns each spec into a plain-English sentence. People spot a wrong sentence more easily than a wrong formula. The text comes from fixed templates, not from a language model, so it always matches the spec exactly.

```
$ veree explain find
find(xs, key): xs must be sorted. Returns Some(i) where xs[i] equals key,
or None when key does not appear in xs.
```

**Failing inputs become tests.** When a proof fails with a counterexample, or a runtime contract check fails, Veree saves the input as a test in `tests/found/`. The test stays after the fix, so the same bug cannot come back.

## Performance model

Veree aims to match C because it has the same runtime cost model as C: no garbage collector, no runtime, and no hidden work. Proven code can beat C-with-checks, because proofs remove checks instead of adding them.

- **No runtime.** The only runtime pieces are an allocator and a panic handler. Both can be replaced, and `no_std` builds have neither.
- **Zero-cost abstractions.** Generics are monomorphized. Iterators and closures inline into plain loops.
- **Proof erasure.** Specs, lemmas and `ghost` code produce no machine code. Once bounds and overflow are proven, their checks are removed.
- **Proofs help the optimizer.** Ownership tells the backend that `&mut` arguments never alias (like C's `restrict`). Proven ranges let it drop sign extensions and pick narrower types.
- **No hidden allocation or copying.** Allocation requires the `alloc` effect. Large values move; copying them needs `.clone()`.
- **Layout control.** `@layout(c)` for C-compatible structs, `@packed`, `@align(n)`, and `@soa` to store a list of structs as a struct of arrays.
- **SIMD.** `Simd[f32, 8]` and friends map to vector registers on native and to SIMD128 on WebAssembly.
- **Two native backends.** LLVM for release builds; a fast, simple backend for debug builds so the edit-check loop stays short.

Performance goal for version 1: within 10% of equivalent C on standard benchmark programs, at `proved` level. This is a target, not a measurement.

## Built for AI

Veree treats an AI model as a first-class user. The compiler is the model's reviewer: it checks every claim, explains every failure as data, and refuses the shortcuts that produce slop.

### Token efficiency

- **Short, common keywords.** Keywords are words that are single tokens in common tokenizers (`fn`, `let`, `if`, `match`).
- **No ceremony.** No braces, semicolons, or lifetime parameters. Effects and types are inferred inside a module and written only at `pub` boundaries.
- **Spec headers.** `veree context <symbol>` prints the signatures and contracts a task needs, without function bodies. A model reads the contract instead of thousands of lines of code.
- **Canonical form.** There is exactly one formatting for any program. Models never spend tokens on style choices, and diffs stay small.

### Constrained generation

The compiler ships its grammar as a machine-readable file (`veree grammar --gbnf`, `--json-schema`). Inference engines can use it to constrain decoding, so a model cannot emit code that fails to parse. A second file lists every name in scope at a cursor position, for type-aware decoding.

### Anti-slop rules

These are compile errors at `checked` level and above, and warnings at `sketch`.

| Rule | Slop it prevents |
| --- | --- |
| No unused variables, parameters, imports, or private functions | Dead code left behind by generation |
| `todo()` and empty bodies only at `sketch` | Stubs presented as finished work |
| Every `fail` must be handled or declared; no catch-all that discards an error | Swallowed errors |
| No `assume` outside `trusted` blocks | Proofs "passed" by assuming the goal |
| Every `pub fn` needs `ensures` or `examples` | Functions with no stated purpose |
| Duplicate code blocks over 40 tokens are flagged | Copy-paste instead of reuse |
| A trait or wrapper with one use inside a closed package is flagged | Needless abstraction |
| Comments that only repeat the next line's identifiers are flagged | Filler comments |

### Spec-diff review

The most dangerous AI failure is weakening a spec until a wrong program passes. `veree diff` reports spec changes separately from code changes, in a section of its own. A change that weakens an `ensures` or strengthens a `requires` is marked, and CI can require human sign-off for it.

### Diagnostics as data

`veree check --json` reports every failure as one object:

```json
{
  "code": "V0412",
  "kind": "postcondition_failed",
  "at": "clamp.vr:6:5",
  "goal": "lo <= result <= hi",
  "counterexample": {"x": 7, "lo": 0, "hi": 5, "result": 7},
  "fixes": [{"edit": "replace 6:5-6:6 with 'hi'", "confidence": "high"}]
}
```

Error codes are stable across versions. The counterexample gives concrete values, which is the fastest way for a model to see what is wrong. The intended agent loop is: write the spec and examples, check them, write the body, verify, read the counterexample, fix. The target is under 100 ms per changed function for incremental checks.

## Compilation pipeline

Proofs are checked once, before code generation, so every target gets the same guarantees. Only the final lowering step differs per target.

Macros expand between parsing and elaboration. `macro name(a, b) = expr` stands for an expression and may be called wherever one may be; `macro name(a, b):` with a block stands for statements and is called on a line of its own. A call is `name!(x, y)`, or `alias.name!(x, y)` for a `pub macro` of a module the file uses. Each parameter becomes the argument's syntax tree, so `square!(n + 1)` means `(n + 1) * (n + 1)`; an argument used twice is evaluated twice. Names the body declares are renamed in each copy, so they never capture or clash with the caller's; other names mean what they mean where the macro is called. Expanded code carries the span of the call, so errors, traps and counterexamples in it point at the call, and it is elaborated, verified and compiled like code written by hand. `veree fmt` keeps macros as written; `veree expand` prints a file with its calls expanded.

A code macro, `macro fn name(a: Str) -> Str:`, is an ordinary function that runs while the program compiles. It takes the source text of each argument as written (a string literal keeps its quotes) and gives source text, which is parsed as one expression where a value is wanted, or as statements when the call is on a line of its own, and then treated like a template macro's body: renamed, given the call's span, expanded again. A file's `macro fn`s are checked as one program with the standard library modules the file uses; they may call each other, and one whose types are not `Str` to `Str` is a helper that cannot be called with `!`. Their `examples:` run when they are checked. A run may take at most a million steps; a trap, a run that does not finish, or text that does not parse is an error at the call.

A code macro may also take and give trees. `Syntax` is the built-in struct `Syntax { kind: Str, text: Str, kids: [Syntax] }`: the parser's tree as `veree ast` prints it, one node per line, the line's first word its `kind`, the rest its `text` (a string piece's text keeps its quotes and escapes, as the dump writes it), the lines under it its `kids`. A parameter of type `Syntax` gets the argument's tree; a `Syntax` result is written out as code and parsed as text is. `quote:` and a block writes a tree as code: the block's one expression's tree, or the block's when it holds statements, with each `{x}` in it replaced by the `Syntax` value `x` (taken with `.clone()`). `quote:` is a block expression like `unsafe:`: it starts a statement or follows `=` or `return`, and one `quote:` cannot hold another. `quote` is a word only before `:` in those places, so it stays a name elsewhere, and `{x}` is read only inside a `quote:` block.

```
macro fn twice(e: Syntax) -> Syntax:
    quote: {e} + {e}
```

```
Source (.vr) -> Parse (canonical AST) -> Elaborate (types, ownership, effects, refinements) -> Verify (SMT, tactics, kernel)
Verify -> Proof export (Lean 4, Rocq, Isabelle/HOL)
Verify -> [proofs erased] -> VIR (SSA intermediate code shared by all targets)
VIR -> Native (LLVM: x86-64, ARM64, RISC-V)
VIR -> C (readable C11 + ACSL contracts)
VIR -> WebAssembly (wasm32; WASI preview 1 now, components later)
VIR -> JavaScript (ES2022 modules + .d.ts types)
VIR -> Web (HTML + CSS from view code)
```

VIR is the one shared intermediate form: proofs, specs and ghost code are gone, but the facts they established (no aliasing, value ranges) stay attached for the optimizer.

## Compilation targets

All targets share one front end and one verified IR, so a proof holds on every target. Each target only changes how the IR is lowered.

| Target | Output | How it maps | Main limit |
| --- | --- | --- | --- |
| Native | ELF, Mach-O, PE for x86-64, ARM64, RISC-V | LLVM for release, fast backend for debug | None; this is the reference target |
| C | Readable C11, one `.c` and `.h` per module | Uses only defined C behavior; contracts emitted as ACSL comments so Frama-C can cross-check | Speed depends on the C compiler used |
| WebAssembly | `wasm32` modules, WASI (preview 1 now, 0.2 components later) | Linear memory, no GC needed; SIMD128 for `Simd` types | No threads without the threads proposal |
| JavaScript | ES2022 modules with TypeScript `.d.ts` files | Ownership erased; `i64` becomes `Number` when proven to fit in 53 bits, else `BigInt` | Slower than WASM for number-heavy code |
| HTML/CSS | Static HTML, scoped CSS, plus a small JS or WASM bundle for interactivity | Compiled from `view` declarations (below) | Only `view` code targets it, not general functions |

### Targets are effects

Each target provides a set of platform effects. A browser build has `dom` and `net` but not `fs`. Calling `fs.read_text` in code built for the browser is a compile error, not a runtime crash. Code with no platform effects builds for every target.

```
veree build app --target native
veree build app --target c
veree build app --target wasm
veree build app --target js
veree build app --target web      # HTML + CSS + JS/WASM
```

### The view layer for HTML and CSS

General code does not compile to HTML. Instead, `view` declarations describe UI, and the compiler turns them into HTML, CSS and a small amount of JS or WASM.

```veree
style card:
    padding: 16
    radius: 8
    color: theme.text
    background: theme.surface

view Counter(start: i32):
    state count = start
    column(gap: 8, style: card):
        text "Count: {count}"
        button "Add one" on click: count += 1
        button "Reset" on click: count = start
```

Styles are typed, so a misspelled property or a wrong unit is a compile error. Each `style` becomes one scoped CSS class.

Views also get checks that plain HTML cannot:

- Every image has `alt` text and every input has a label.
- Static text and background colors meet WCAG AA contrast.
- Internal links point to views that exist.
- State updates are type-checked, and `state` can only change inside event handlers.

A view has contracts of its own. They come before what it shows: `requires` lines about its parameters, then its `state` lines, then `invariant` lines about its states.

```veree
view Progress(part: i64, whole: i64):
    requires 0 <= part <= whole
    requires 0 < whole <= 1000
    text "{part * 100 / whole}%"

view App():
    state done = 0
    invariant 0 <= done <= 5
    column:
        Progress(part: done, whole: 5)
        if done < 5:
            button "One more" on click: done += 1
```

The prover shows that no click, typed text or first value can make a check on the page fail. It proves each expression and click handler from what is true wherever that code runs: the view's `requires` and `invariant`s, the conditions of the `if`s around it, and the range or array of the `for`s around it. In turn it proves that:

- the `invariant`s hold of the first values of the states;
- they hold again after each click, and after any text typed into a field;
- the `requires` hold wherever another view shows this one.

An `invariant` reads states only, since a parameter can change while the states stay. Where a rule is not proved, the page checks it as it runs, and one that fails replaces the page with the message, as any failed check does. A page at `@level proved` is not built until everything on it is proved.

## Standard library and tooling

The standard library is specified, not just documented: every public function has contracts, and the core modules ship at `proved` level.

| Module | Contents | Level |
| --- | --- | --- |
| `core` | `Option`, `Result`, iterators, `Copy`/`Clone`/`Eq`/`Ord`, integer and float math | `proved` |
| `collections` | `filled(value, n)` (an array of `n` copies; there is no `[x; n]`), `List`, `Map`, `Set`, `Deque`, `Arena`, `Ring` | `proved` |
| `text` | UTF-8 strings, formatting, parsing | `proved` |
| `math` | Lemmas on integers, lists, sets and orders | `proved` |
| `mem` | Allocators, `Box`, `Rc`, `MaybeUninit` | `certified` for the safe API; internals `trusted` |
| `io`, `fs`, `net`, `time` | Platform access through effects | `checked` |
| `task` | Scoped threads, channels, locks with levels, `async` | `checked` |
| `ui` | `view`, `style`, layout, events, themes | `checked` |

### One tool

The `veree` binary does everything:

| Command | What it does |
| --- | --- |
| `veree new` | Create a package |
| `veree build --target <t>` | Compile for a target |
| `veree check` | Type, ownership and proof check; `--json` for agents |
| `veree test` | Run `test` blocks, `examples` and generated property tests; choose tests, repeat a random one by its seed |
| `veree add`, `fetch`, `update`, `remove` | Packages from git repositories or folders, fixed by `veree.lock` |
| `veree fmt` | Rewrite into canonical form |
| `veree context <symbol>` | Print the specs a task needs, without bodies |
| `veree diff` | Show code changes and spec changes separately |
| `veree trust` | List every axiom, `unsafe` block, imported theorem and foreign function the package depends on |
| `veree export --lean` / `--rocq` / `--isabelle` | Export statements and proofs |
| `veree grammar` | Print the grammar for constrained decoding |

The language server shows the current proof goal at the cursor, like Lean's infoview, and offers counterexamples inline. Builds are reproducible: the same source, lock file and compiler version give the same bytes.

### Safer packages

**Effects as permissions.** The package manifest lists which effects each dependency may use.

```
[deps]
log = { version = "2.1", effects = ["io"] }
```

If a new version of `log` starts needing `net`, the build stops: “log 2.2 asks for a new effect: net. Approve with `veree approve log net`.” A library that quietly starts sending data over the network cannot get into a build unnoticed.

**Automatic version numbers.** `veree publish` compares the public specs with the last release and picks the smallest allowed version bump:

| Change | Required bump |
| --- | --- |
| A public function removed, an `ensures` weakened, a `requires` strengthened, or a new effect added | Major |
| A new public function or type | Minor |
| Function bodies changed, all public specs the same | Patch |

It refuses to publish with a smaller bump than the specs require.

**Trust diffs.** `veree trust --diff` runs on every dependency update and lists any new `unsafe` blocks, axioms, or imported theorems.

### Testing and debugging

- **Repeatable runs.** Randomness and time come only through the `rand` and `clock` effects. The same inputs always give the same output, so a failing test fails every time.
- **Record and replay.** `veree run --record` saves the result of every effect to a trace file. `veree replay <trace>` reruns the program exactly, and the debugger can step backward through it.
- **Concurrency explorer.** `veree check --explore` runs scoped tasks under every possible thread ordering, up to limits you set (`--tasks 3 --steps 50`). It reports a deadlock or race together with the exact ordering that causes it.

## Full example: a proven ring buffer

This module is a fixed-size queue that never allocates after creation. At `proved` level it compiles with no runtime checks at all.

```veree
@level proved
module ring

## A fixed-capacity first-in, first-out queue.
pub type Ring[T, cap: usize]:
    where 0 < cap <= usize.max / 2
    buf: Array[Option[T], cap]
    head: usize where head < cap
    len: usize where len <= cap
    invariant forall i in 0..len: buf[(head + i) % cap] is Some

pub type Full

impl Ring[T, cap]:
    pub fn new() -> Self:
        ensures result.len == 0
        Ring(buf: collections.filled(None, cap), head: 0, len: 0)

    pub fn push(&mut self, x: T) -> Result[(), Full]:
        ensures old(self.len) < cap implies self.len == old(self.len) + 1
        ensures old(self.len) == cap implies result == Err(Full)
        if self.len == cap: return Err(Full)
        self.buf[(self.head + self.len) % cap] = Some(x)
        self.len += 1
        Ok(())

    pub fn pop(&mut self) -> Option[T]:
        ensures (result is None) == (old(self.len) == 0)
        ensures result is Some implies self.len == old(self.len) - 1
        if self.len == 0: return None
        let x = self.buf[self.head].take()
        self.head = (self.head + 1) % cap
        self.len -= 1
        x

test "fills, rejects, then drains in order":
    var r = Ring[i32, 2].new()
    assert r.push(1) == Ok(())
    assert r.push(2) == Ok(())
    assert r.push(3) == Err(Full)
    assert r.pop() == Some(1)
    assert r.pop() == Some(2)
    assert r.pop() == None
```

What the verifier proves, with no proof steps written by hand:

- Every array index is in range, so no bounds checks are emitted.
- `head + len` cannot overflow. The `cap <= usize.max / 2` bound is there because the verifier reports the overflow without it, with a counterexample.
- `push` and `pop` both keep the type invariant, so `pop` never returns `None` from a non-empty ring.
- Both functions terminate, and neither can panic.

The same file builds for every target and exports its proofs:

```
veree build ring --target c        # ring.c + ring.h, with ACSL contracts
veree build ring --target wasm
veree build ring --target js       # ring.js + ring.d.ts
veree export ring --lean           # statements and proofs for Lean 4
```

## Limits, open questions and roadmap

The hardest part of Veree is not the compiler; it is keeping proofs cheap enough that people and models actually write them.

### Known limits

- **Wrong specs stay wrong.** `examples`, property tests and spec-diff review reduce this risk but cannot remove it.
- **Some proofs need people.** Automation is weak on nonlinear arithmetic, floating point, and pointer-heavy data structures. Some true facts cannot be proven automatically at all.
- **Floats are hard to prove.** Float specs default to error bounds (`abs(result - expected) <= 1e-9`), not exact equality.
- **Solver drift.** An SMT proof can break when the solver version changes. Proof caching and certificate export reduce this.
- **Second-class references cost flexibility.** Linked graphs and intrusive lists need arenas, handles, or `unsafe`.
- **Verification slows builds.** Incremental, per-function checking and the proof cache are required, not optional. The spec strength check and concurrency explorer are slower still, so they run in CI rather than on every save.
- **JavaScript is slower.** 64-bit integers that cannot be proven small become `BigInt`.

### Open questions

1. Should `proved` be the default level for new packages, or `checked`?
2. How much of Veree Core should match Lean 4 exactly, given that Lean changes over time?
3. Should async be an effect only, or also a separate function color?
4. Which anti-slop rules give false positives often enough to stay warnings?
5. How should `view` handle server-side rendering and hydration?

### Build roadmap

1. **Core compiler.** Parser, canonical formatter, types (with distinct types, units of measure and no implicit conversions), must-use results, ownership, effects, C backend, JSON diagnostics, grammar export. Gate: the lexer and parser compile themselves.
2. **Verifier.** Contracts, SMT integration, proof cache, spec strength check, plain-English spec summaries, failing inputs saved as tests, state types, linear types, Secret and Untrusted types, resource contracts, `sketch` to `proved` levels. Gate: `core` and `collections` pass at `proved`.
3. **Native and WebAssembly.** LLVM and the fast debug backend; WASI components. Gate: benchmark programs within 10% of C.
4. **AI tooling.** `veree context`, `veree diff`, anti-slop rules, effect permissions, automatic version bumps, record and replay, the concurrency explorer, a public benchmark of model pass rates on Veree tasks. Gate: models solve more tasks in Veree than in Rust at equal token budgets.
5. **Web.** JavaScript backend, `view` and `style`, accessibility checks. Gate: a full web app built from one codebase.
6. **Certified level.** Small kernel, proof export to Lean, Rocq and Isabelle, translation validation. Gate: the kernel's own proofs re-check in Lean.
