# Veree

*Hey! It's me! It's Veree! Program everything!*

> [!WARNING]
> **Veree is in its early stages.** The language still changes, and programs that work today may not work with the next version. Nobody has reviewed its security, its cryptography is unaudited, and mistakes in the prover have been found before. Use it to experiment and to learn, not for anything where a failure costs money, data or safety.

Veree is a systems language with Python-style syntax, Rust-style safety and built-in contracts. It is designed for AI to write:

- short syntax with **exactly one way to write each thing** (one loop, one conditional, one way to build a string);
- **one canonical format**, which `veree check` enforces;
- **contracts** (`requires`, `ensures`, `invariant`, `decreases`) as part of the language;
- **errors as structured data**: stable codes, spans and hints, as text or JSON.

This repository holds the compiler, twice: written in Rust (`crates/`), and written in Veree itself (`selfhost/`), which compiles itself. Tests require both to give the same output. It checks, interprets, tests and proves programs, and builds them for C, WebAssembly, JavaScript, web pages, AArch64, x86-64 and LLVM. A program must behave the same in the interpreter and on every target, and tests enforce that too. The full design is in [docs/SPEC.md](docs/SPEC.md). **AI agents: read [AGENTS.md](AGENTS.md) to learn to write Veree.**

**Status: experimental.** The language still changes. "Proved" means that the prover and Z3 found no way for a check to fail; both are programs, and mistakes in the prover have been found and fixed before ([docs/DECISIONS.md](docs/DECISIONS.md), decisions 326 and 331). It does not cover running out of memory or stack, or a contract that says something other than what you meant. Do not rely on it for anything that matters yet.

## A taste

```veree
# The largest element of a non-empty array, with loop invariants that
# `veree prove` uses to prove both `ensures`.
fn max_of(xs: [i32]) -> i32:
    requires xs.len > 0
    ensures forall j in 0..xs.len: result >= xs[j]
    ensures exists j in 0..xs.len: result == xs[j]
    var best = xs[0]
    var at = 0
    for i in 1..xs.len:
        invariant forall j in 0..i: best >= xs[j]
        invariant 0 <= at < xs.len and best == xs[at]
        if xs[i] > best:
            best = xs[i]
            at = i
    best

fn main():
    let temps: [i32] = [12, -3, 27, 19, 27, 4]
    print("max temperature: {max_of(temps)}")
    let single: [i32] = [-8]
    print("max of one: {max_of(single)}")
```

```
$ veree run examples/max_of.vr
max temperature: 27
max of one: -8
$ veree build --target c examples/max_of.vr && ./examples/max_of
built examples/max_of
max temperature: 27
max of one: -8
$ veree prove examples/max_of.vr
proved 15 of 15 checks
```

`veree prove` uses the Z3 solver to show that no runtime check can fail: every contract, and every integer overflow, division by zero and index. What it cannot prove comes back as an error with a counterexample written as Veree values:

```
[V0300] Error: in `last`, could not prove that index `b.items.len - 1` is within the bounds of `b.items`
 9 │     b.items[b.items.len - 1]
   │ Help: it fails when b = Box(items: [], limit: 2)
```

Each counterexample is also run in the interpreter, so the hint says whether it is a real bug (`running next(2147483647) traps: integer overflow in + (i32)`) or only a contract too weak for the proof. `veree prove --save` keeps the real ones as tests in `tests/found/`, and `veree test` reruns them. `veree build --target c --proved` leaves the proved checks out of the C code. Z3's answers are kept in `~/.cache/veree/proofs` by the exact text it was asked, so a second run proves only what changed and reports exactly what a fresh run would (`VEREE_PROOF_CACHE=off` turns this off, `VEREE_PROOF_CACHE=DIR` moves it).

Proofs show that code meets its spec, so Veree also checks the spec. `veree explain` turns each contract into a sentence ("Promises: the result is between lo and hi, inclusive."). `veree check --strength` changes proved code in small ways and reports any change that every proof still accepts. In a function that sums an array but only promises `0 <= result`, deleting the addition still proves.

A second kernel can check the proofs too. `veree export --lean file.vr` writes file.lean: the pure functions over integers, booleans, text, and arrays, structs and sum types of them as Lean 4 definitions (text is the `List` of its bytes, an array a `List`, a changed element or field a copy with it replaced; a struct is a Lean structure; a sum type is an inductive type, `match` is Lean's `match`, and `Option` is Lean's), each loop as a recursive helper with a lemma for its invariants, each recursive function with a `decreases` measure as a definition by well-founded recursion, and each `ensures` as a theorem with a proof (by induction along the recursion for recursive functions). If Lean is installed, the export runs it; a proof Lean does not accept becomes `sorry`, and the command says which. Integers are Lean's `Int`, so Lean re-checks what each function computes, while the absence of overflow stays Z3's proof. A file at `@level certified` builds only when every function in it without effects is exported and Lean re-checks every proof about it (examples/sums.vr, examples/traffic.vr, tests/golden/certified); examples/max_of.vr is an array function Lean re-checks.

Code the prover cannot follow goes in an `unsafe:` block that starts with what it promises. The prover assumes those `trusted ensures` lines instead of reading the block, every run still checks them (and the block's own runtime checks), and `veree trust` lists every such block, so what the program rests on without proof is never hidden. From examples/isqrt.vr:

```veree
    unsafe:
        trusted ensures 0 <= result <= 1000
        trusted ensures result * result <= n < (result + 1) * (result + 1)
        var r = 0
        for (r + 1) * (r + 1) <= n:
            decreases n - r * r
            r += 1
        r
```

Contracts are also checked at runtime. A broken contract, an integer overflow, a division by zero or an out-of-bounds index stops the program with a precise message and exit code 101, in both backends:

```
runtime error at trap_requires.vr:9:11: requires of `clamp` failed: lo <= hi
```

## Build

To install with pip or Homebrew once there is a release, see [docs/INSTALL.md](docs/INSTALL.md). To build it, you need Rust 1.88 or newer and a C compiler available as `cc` (or set `$CC`). Two more are optional:

- **Z3**, for `veree prove` and code at `@level proved` (`brew install z3`, or set `$VEREE_Z3`). Use a recent version: Z3 4.8, which some Linux systems still package, gives up on checks that a newer one proves; `pip install z3-solver` gets a new one there.
- **Node.js** 20 or newer, to run programs built for JavaScript, WebAssembly or WASI.

Veree is developed on macOS with an Apple processor. On Linux it builds with GCC or Clang, and has been tested on Arm64 (Debian 13); it has not been tested on an x86-64 Linux machine, nor on Windows.

```sh
cargo build --release
# the binary is target/release/veree
```

## Commands

Every command takes one `.vr` file.

| Command | What it does |
| --- | --- |
| `veree tokens file.vr` | Print the token stream, including INDENT and DEDENT |
| `veree ast file.vr` | Print the parsed syntax tree (`--json` as nested JSON, `--spans` with each node's span) |
| `veree fmt --from-json tree.json` | Read a program written as a JSON syntax tree and write it as canonical source, `tree.vr` |
| `veree fmt file.vr` | Rewrite the file into its canonical layout (`--check` only reports) |
| `veree check file.vr` | Check syntax, format, names, types and the one-way rules (`--json` for machine-readable errors) |
| `veree run file.vr` | Check, then run with the interpreter |
| `veree prove file.vr` | Check, then prove with Z3 that no runtime check can fail (`--json` for machine-readable errors, `--save` to keep confirmed failing calls in `tests/found/`) |
| `veree explain file.vr` | Say every contract in plain English, from fixed templates |
| `veree export --lean file.vr` | Write file.lean: the pure functions, their loops and contracts as Lean 4 definitions and theorems; Lean re-checks the proofs if it is installed |
| `veree trust file.vr [--json]` | List what the program rests on without proof: each `unsafe:` block with its `trusted ensures` lines, and the tools every program trusts |
| `veree check --strength file.vr` | Change proved code in small ways and report each change every proof still accepts: a sign the spec is too weak |
| `veree test file.vr` | Run examples, `test` blocks and property tests, then the failing calls saved in `tests/found/` (they fail until the bug is fixed). `-k TEXT`, `--tag A` and `--skip-tag A` choose tests, `--list` names them, `--seed` and `--seeds` pick random inputs, `--slowest N` ranks them |
| `veree names file.vr LINE:COLUMN` | List the local names in scope at that place, with their types and whether each is a parameter, a `var` or a `let` (`--json` too); for editors and for decoding that knows what a name may be |
| `veree context file.vr [symbol]` | Print the specs a task needs without function bodies: the whole file, or a function, type or `Type.method` with what it uses |
| `veree diff old.vr new.vr` | Report spec changes apart from code changes; mark a weaker `ensures` or a stronger `requires` (decided by Z3, with an example input) for review, and name the smallest allowed version bump |
| `veree run --record trace file.vr` | Run, and save the input the run read and what it printed to a trace (JSON) |
| `veree replay trace` | Rerun the recorded program, as it is now, on the recorded input; report the first difference in output, trap message, exit code or input read |
| `veree approve dep effect` | Allow dependency `dep` the effect `effect` in `./veree.toml` |
| `veree add name source` | Use the package at `source`, a git address or a folder, as `name` (`--tag T` or `--rev COMMIT` picks the version); lists the effects it asks for and allows none |
| `veree fetch` | Get the packages that `veree.lock` names and check their SHA-256 (`--locked` fails if the lock file would change); `veree update [name]` moves to newer versions, `veree packages` lists them, `veree remove name` drops one |
| `veree new folder` | Create a package: `veree.toml` and a `main.vr` that already checks and passes `veree test`; with `--web`, a web app |
| `veree publish folder` | Release a package: compare its specs with the last release in `.veree/release/` and pick the smallest allowed version bump, or refuse a version in `veree.toml` that is too small |
| `veree grammar` | Print the grammar of canonical Veree as GBNF, for inference engines that constrain decoding; `--check file.vr` says where a file leaves it; `--json-schema` prints the JSON Schema of the syntax tree that `veree ast --json` writes and `veree fmt --from-json` reads |
| `veree build --target c file.vr` | Check, then write `file.c` and compile it to the executable `file` (`--proved` leaves out the checks Z3 proves) |
| `veree build --target wasm file.vr` | Check, then write the WebAssembly module `file.wasm` and its runner `file.wasm.mjs`; run it with `node file.wasm.mjs` (`--proved` as for C) |
| `veree build --target wasi file.vr` | Check, then write `file.wasm`, one module that any WASI runtime runs: `wasmtime --dir . file.wasm` (`--proved` as for C) |
| `veree build --target js file.vr` | Check, then write the JavaScript module `file.mjs`; run it with `node file.mjs` (`--proved` as for C; it also runs on JavaScript numbers, not `BigInt`, the functions proved to keep every integer within 2^53) |
| `veree build --target web file.vr` | Check, then write the page `file.html` from the file's `style` and `view` declarations, starting at `view App():` |
| `veree build --target native file.vr` | Check, then write assembly `file.s` and link it into the executable `file` (arm64 and x86-64, macOS and Linux; `--arch x86-64` or `--arch arm64` picks the processor, on a Mac either; `--proved` as for C) |
| `veree build --target llvm file.vr` | Check, then write the program in LLVM's language as `file.ll`; clang optimizes it and links it into `file` (about as fast as the C build; `--proved` as for C) |

With `VEREE_DRIVER=veree` in the environment, every command runs in the driver written in Veree (selfhost/veree.vr) instead, built once and cached; see Self-hosting.

Exit codes: 0 success, 1 compile errors, 2 bad usage, 101 runtime error.

## The language so far

| Feature | Example |
| --- | --- |
| Bindings | `let x = 1` (immutable), `var n: i32 = 0` (mutable) |
| Types | `i32`, `i64`, `f64`, `bool`, `Str`, `()`, `[T]`, `Option[T]`, `Result[T, E]` |
| Functions | `fn area(w: f64, h: f64) -> f64: w * h` |
| Function values | `fn(x: i64) -> i64: x * k` (a lambda: one expression, copies `k`), a named function as a value, the type `fn(i64) -> i64`, and a call `f(3)`; pure, never compared with `==` (examples/ranking.vr) |
| Structs | `type Point:` with indented fields; `Point(x: 1, y: 2)`; `p.x` |
| Sum types | `type Shape = Circle(r: f64) or Empty`, used with an exhaustive `match` |
| Distinct types | `type UserId = distinct i64`; `UserId(5)`, `id.raw` |
| Methods | `impl Point:` with `fn moved(self, dx: i64) -> Point`; `p.moved(1)`, `Point.origin()` |
| Generics | `fn first[T](xs: [T]) -> Option[T]`, `type Pair[A, B]:`; type arguments are inferred |
| Modules | `use stats.summary` loads `stats/summary.vr` (which starts with `module stats.summary`); its `pub` items are `summary.Summary`, `summary.f(x)`. Modules of one package may use each other in a cycle |
| Conditionals | `if` / `elif` / `else`, an expression |
| Loops | `for:`, `for cond:`, `for x in xs:`, `for i in 0..n:` with `break`, `continue` |
| Bits | Methods of `i32` and `i64`: `bit_and`, `bit_or`, `bit_xor`, `bit_not`, `shift_left`, `shift_right`, `shift_right_zeros`, `count_ones` (examples/checksum.vr) |
| Strings | `"Hello, {name}!"`; interpolation is the only way to build strings. `s.len` is in bytes (UTF-8), `s[i..j]` slices at character boundaries, `s.byte(i)` reads one byte (0 to 255), `Str.join(parts, sep)` joins; `Str.from_bytes(bytes)` makes text of an `[i64]`, if it is valid UTF-8 |
| Conversions | `i64(x)` when lossless, `x.try_into[i32]()` returning `Option` |
| Contracts | `requires`, `ensures` with `result` and `old(x)`, `invariant`, `decreases`, `assert`, `forall`/`exists` |
| Refinement types | `type Percent = i64 where 0 <= self <= 100`; `let p: Percent = 50` checks the value, `p + 1` reads it as an i64, and `veree prove` uses the fact |
| Traits | `trait Show:` with `fn show(self) -> Str` and `law`s; `impl Show for Point:`, also for built-in types (`impl Show for i64:`); `fn describe[T: Show](x: T)`; laws are proved for every `impl` |
| Ownership | every array has one owner: `let b = a` moves it, and `a` cannot be used after; `a.clone()` copies; `fn total(xs: &[i64])` called as `total(&xs)` lends it; `fn grow(xs: &mut [i64])` called as `grow(&mut xs)`, and `fn add(&mut self, x: i64)`, may change it |
| Units of measure | `let d: f64[m] = 120.0`, `type usd = unit`, `i64[usd](n)`; `d / t` is `f64[m/s]`, `d + t` is an error; units are erased after checking and printed after the number |
| Checked floats | `==` on floats (or values holding them) is an error; `a.near(b, 0.001)` compares with a tolerance |
| State types | `type Door[S: Closed or Open]:`; `fn open(d: Door[Closed]) -> Door[Open]`; state values move, so a closed door cannot be used as open |
| Linear types | `@linear type Tx:` values are used up exactly once, by functions in `impl Tx:`; forgetting `Tx.commit(t)` is an error. `@must_use` types cannot be ignored |
| Secret values | `Secret[i64]`, `Secret[Str]`: never printed, compared with `==`, used as an index or to decide a branch; `a.ct_eq(b)` compares in constant time; C programs that use one overwrite memory before freeing it |
| Resource contracts | `ensures alloc 0` (checked: nothing allocates); `ensures steps <= 4 * data.len` (loop iterations and calls, checked at runtime and proved) |
| Proof levels | `@level sketch`, `checked` (default) or `proved` on a file's first line; `proved` code must finish and `veree build` proves it and drops its checks; code calls only code at its own level or higher |
| Macros | `macro square(x) = x * x` and `macro swap(a, b):` with a block; `square!(n + 1)` is `(n + 1) * (n + 1)` because arguments are syntax trees; a macro's own names are renamed in each copy; `pub macro` and `alias.name!(x)` across modules; `veree expand file.vr` shows the expanded code |
| Code macros | `macro fn show(e: Str) -> Str: "print(\"{e} = \{{e}\}\")"` runs at compile time on the source text of the arguments, and the text it gives takes the call's place; its `examples:` run when it is checked, and it may call `std.text` |
| Untrusted input | `read_line()` gives `Option[Untrusted[Str]]`; it reaches `Html`, `Sql`, `ShellArg` and `SafePath` only through `Html.escape`, `Sql.quote`, `ShellArg.quote` and `SafePath.check`; `"<li>{Html.escape(x)}</li>"` is `Html`, and kinds do not mix |
| Effects | `pub fn log(s: Str) ! io:`; `io` (prints), `diverge` (a loop without `decreases`), `task` (cells and locks), `rand` (`random(lo, hi)`) and `clock` (`now()`); a `pub fn` lists exactly its effects, private ones are inferred, a function without `!` is pure |
| Files and programs | `read_file(path)` gives `Result[Untrusted[Str], Str]`, `write_file(path, text)` `Result[(), Str]` (effect `fs`); `run_program("cc", ["-o", "a", "a.c"], "")` gives `Result[Exit, Str]` with `exit.code`, `exit.out`, `exit.err` (effect `proc`); `program_args()` is the command line after the program (`veree run file.vr a b`); `eprint(x)` prints on the error output and `exit(code)` ends the program with a code. Every backend gives the same values and messages |
| Network | `exchange("example.com:80", data)` sends text over TCP and gives what comes back until the other side closes, `Result[Untrusted[Str], Str]` (effect `net`); `exchange_tls` does the same over TLS and checks the certificate; `std.http` has `get(url)` and `post(url, kind, body)` for `http://` and `https://`. A server is `http.Server.listen("127.0.0.1:8080")`, or `listen_tls(address, certificate, key)` for HTTPS, and `server.next()`; each request must be answered, or the program does not compile |
| Random numbers, time | `random(1, 7)` draws from 1 up to 6; `now()` is milliseconds since 1970. A run is seeded by `VEREE_SEED` (else the time) and `VEREE_CLOCK` gives a fake clock; tests fix both, so every backend prints the same, and `veree run --record` keeps the seed and each clock reading for `veree replay` |

Literals default to `i64` and `f64`. There are no implicit conversions, so `i32 + i64` is an error. An ignored `Option` or `Result` is an error. The examples in [examples/](examples/) show each feature in a complete program: `clamp`, `max_of`, `fib`, `gcd`, `point` (structs), `shapes` (sum types, `match`, `Result`), `user_id` (distinct types), `primes` (growable arrays), `queue` (a generic type with `&mut self` methods), `report` (a program in two files), `ledger` (fully proved), `scores` (effects), `grades` and `thermostat` (refinement types), `shapes_trait` (traits with a law) `inventory` (ownership and borrows, fully proved) `fuel` (units of measure, fully proved) `sensor` (checked floats) `orders` (state types, fully proved), `transfer` (linear types, fully proved), `vault` (secret values, fully proved), `adler` (resource contracts, fully proved), `invoice` (a module at `@level proved`), `guestbook` (untrusted input; reads guestbook.in), `sieve` (the same program on every target, fully proved), `dice` (random numbers), `evaluate` (two modules that use each other), `macros` (macros, fully proved), `code_macros` (code that runs while compiling), `life` (Conway's Game of Life: a struct with methods), `rpn` (a calculator whose every mistake is a `Result` value), `roman` (a refinement type for years, with `examples:` and a `test` block), `search` (binary search, fully proved), `codebreaker` (Mastermind scored with loop invariants, and property-tested) `trip` (units: a time is a distance over a speed), `ranking` (function values), `columns` (a trait on built-in types), `notes_server` (a web server) and `collatz` (a loop-heavy program to compare targets).

### One way to write it

The checker rejects the second way to write anything, and each rejection hints at the first way:

```
[V0108] Error: `return` on the last line is not needed
   ╭─[ err_final_return.vr:3:5 ]
 3 │     return y
   │ Help: remove `return`: the last expression of a block is its value
```

`while`, `x++`, `a ? b : c`, `+` on strings, a final `return`, `_` on a program's own sum types, and unformatted code are all errors. So are habits from other languages, such as `&&`, `;`, `f"..."`, `null`, `True` and `range(n)`, each with a hint at the Veree form.

### Examples and tests

`examples:` lines after a function's contracts are calls with their expected results, and `test` blocks are ordinary code with `assert`s. `veree test` runs both, and then calls every function that has an `ensures` with a hundred generated arguments its `requires` accepts, reporting the first call that traps, such as `half(-3)` breaking `ensures 2 * result <= x`. An example that breaks the function's own `ensures` fails too, so a wrong spec shows up as soon as someone writes down what they expect:

```veree
fn clamp(x: i64, lo: i64, hi: i64) -> i64:
    requires lo <= hi
    ensures lo <= result <= hi
    examples:
        clamp(-5, 0, 10) == 0
        clamp(42, 0, 10) == 10
    if x < lo: lo
    elif x > hi: hi
    else: x

test "a value already in range is kept":
    for x in 0..11: assert clamp(x, 0, 10) == x
```

When a comparison in a test fails, both sides are shown. A test with parameters runs with random inputs, a failing input is made as small as possible, and the report ends with the command that repeats it:

```veree
@tag("lists")
test "reversing twice gives the same" (xs: [i64]):
    assert reversed(&reversed(&xs)) == xs
```

Tests read and write files in memory, see a fixed clock and fixed random numbers, and cannot start programs or use the network. `@skip("why")` leaves a test out. See examples/testing.vr.

### Tasks

Concurrency is structured: `spawn:` only works directly inside a `scope:` block, which waits for all its tasks. A task reads the variables around it but cannot change them; tasks share changing values through `Shared[T]` cells and order their work with locks. Reading or changing a cell is the effect `task`, so a `pub fn` that does it says `! task`:

```veree
pub fn add(total: Shared[i64], guard: Lock, n: i64) ! task:
    guard.acquire()
    total.set(total.get() + n)
    guard.release()

fn main():
    let total = Shared.new(0)
    let guard = Lock.new()
    scope:
        for n in [3, 5, 8]:
            spawn: add(total, guard, n)
    print(total.get())
```

A task that ends holding a lock, takes a lock it holds or releases one it does not hold stops with a runtime error.

A lock can carry a level in its type, `Lock[1]`, `Lock[2]`, and locks with levels are taken in increasing order of level. The checker follows the levels held through each function and the functions it calls, and taking a lock while one of the same or a higher level may be held is an error, so two tasks can never each wait for a lock the other holds. examples/accounts.vr guards balances with a `Lock[1]` and a log with a `Lock[2]`.

A cell cannot hold an array, so tasks hand back results that do on a `Channel[T]`: `ch.send(v)` moves `v` into the channel, and `ch.receive()` takes the oldest value as `Some(v)`, or `None` when nothing is waiting. It never waits, so a program collects the results after the `scope:` that ran the tasks:

```veree
pub fn squares(out: Channel[[i64]], n: i64) ! task:
    var xs: [i64] = []
    for i in 0..n: xs.push(i * i)
    out.send(xs)

fn main():
    let results: Channel[[i64]] = Channel.new()
    scope:
        spawn: squares(results, 3)
        spawn: squares(results, 5)
    for:
        match results.receive():
            Some(xs): print(xs.len)
            None: break
```

examples/pipeline.vr sorts numbers into primes and the rest this way.

Every backend runs a task to completion where it is spawned, unless a C build asks for threads: `veree build --target c --threads` runs each task on a thread of its own while there are processors for it (`VEREE_THREADS_MAX` changes how many), and inline in the spawning code past that. A task gets copies of the values it reads; a `scope:` waits for its tasks, also before a `return` or `break` leaves it; `acquire` waits while another task holds the lock, and when every task waits the program stops with a deadlock error. A run is one of the orders the explorer tries, so a program it finds no difference in prints the same on threads; examples/parallel.vr splits work over four tasks this way. `veree check --explore` runs the tasks in other orders and reports one whose result differs, with the order that causes it. Without the lock, `add` is `total.set(total.get() + n)` on one line, and the explorer finds the lost update:

```
the result depends on the order of the tasks' steps
default order: prints
    16
this order: prints
    11
the order:
    main: spawn task 1 (line 7)
    task 1: `total.get()` (line 1)
    main: spawn task 2 (line 7)
    task 2: `total.get()` (line 1)
    task 2: `total.set(total.get() + n)` (line 1)
    task 1: `total.set(total.get() + n)` (line 1)
    ...
```

It also finds deadlocks (two tasks taking two locks in opposite orders) and `assert`s that hold only in some orders.

### Views

A page is described with `style` and `view` declarations, and `veree build --target web app.vr` writes `app.html`: scoped CSS, the program's functions as JavaScript, and a small runtime. Each expression of a view is checked like any code and must be pure; only click handlers change the view's `state`. From tests/golden/web/counter.vr:

```veree
style panel:
    padding: 16
    radius: 8
    background: "#f4f4f4"

view Counter(start: i64, step: i64):
    state count = start
    column(gap: 8, style: panel):
        text "Count: {count}"
        row(gap: 4):
            button "Add {step}" on click: count += step
            button "Reset" on click: count = start
        if count >= 10: text "That is a lot"

view App():
    column(gap: 16):
        Counter(start: 0, step: 1)
        link "About" to: About
```

Shared values go in one `theme:` block (`text: "#1a1a1a"`), which styles use as `theme.text`. The checker rejects text with too little contrast against its background (WCAG AA), images without `alt` text, text fields without a label (`input "Your name" bind: name`), links to views that do not exist, unknown style properties and handlers with effects. examples/todo.vr is a to-do list page whose functions also run with `veree run` and `veree test`.

`veree prove` covers pages too. A view says what it needs of its parameters with `requires`, and what always holds of its states with `invariant`:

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

The prover shows that no first value, click or typed text breaks an `invariant` or fails any other check on the page, and that each view is shown only with parameters its `requires` allow. Without the `if done < 5`, it reports the button: `could not prove that this click keeps the invariant: 0 <= done <= 5`, `it fails when done = 5`. Rules not proved are checked as the page runs. A page whose file says `@level proved` is built only when all of it is proved.

Views and styles can live in modules: `pub view Stat(...)` and `pub style frame` in `ui/panels.vr`, used after `use ui.panels` as `panels.Stat(label: "Home", value: home)` and `style: panels.frame`. The theme stays in the main file, and every module's styles may use it. examples/scoreboard.vr builds its page from examples/ui/panels.vr.

### Self-hosting

Phase 7 rewrites the compiler in Veree, one stage at a time, each required to match its Rust stage exactly on every file in the repository. selfhost/lexer.vr was the first: `veree run selfhost/lexer.vr < file.vr` prints the same tokens as `veree tokens file.vr`. selfhost/parser.vr is the second: it prints the same tree as `veree ast --spans file.vr`, spans included, on all of the more than 400 files in the repository that the Rust parser accepts. Its parts are modules in selfhost/syntax, each with examples that `veree test selfhost/syntax/parse.vr` runs. selfhost/formatter.vr is the third: it writes what `veree fmt` writes, on every file and on each file with its blank lines removed or doubled. selfhost/checker.vr is the fourth: it prints the first error the Rust checker reports, its code and position, or `ok`, on every program in the repository, more than 300 programs, its own source included; it runs code macros in the interpreter in Veree. selfhost/compiler.vr is the fifth, a backend: it writes C for everything the checker covers, and each program it compiles runs exactly as the interpreter runs it. The stages read whole programs on standard input, as the Rust loader finds them. The compiler in Veree compiles itself: built once by the Rust compiler, it writes C for its own source, and the compiler built from that C writes exactly the same C again (crates/veree-cli/tests/bootstrap.rs), so the Rust compiler is now only needed to start. The stages read their source as `Untrusted[Str]`, so even the compiler cannot misuse the text it reads.

selfhost/veree.vr puts the stages together as a command: `veree` written entirely in Veree, with every command of the Rust `veree`. It reads its files and modules itself (and the standard library, which it carries), and runs `tokens`, `ast`, `fmt`, `expand`, `check` (with the anti-slop rules, selfhost/slop, and the same syntax errors as Rust), `explain`, `trust`, `context`, `grammar` (the GBNF, the JSON Schema, and `--check` with an Earley recognizer in Veree), `approve`, `new`, `run` (also `--record`), `replay`, `check --explore`, `build --target js|wasm|native|llvm|web` (WebAssembly from selfhost/wasm, run with `node FILE.wasm.mjs`; AArch64, x86-64 and LLVM's language from that module, selfhost/native), `prove` (with a prover written in Veree, selfhost/prove, which proves and refutes the same goals as Rust's), `diff`, `publish`, `check --strength`, `export --lean` (the same Lean file, selfhost/export), `test` (with the calls saved in tests/found/) and `build`; `build` writes the C (with `--threads`, each task on a thread) and runs `cc`, and `run` interprets the program with an interpreter written in Veree (selfhost/run), which gives the same output, errors and exit code as `veree run` on every program it covers (all but files and programs: the interpreter holds the program's text as `Untrusted`, which cannot name a file or a program unchecked). `test` runs examples, `test` blocks and property tests in that interpreter and reports them line for line as `veree test` does, with the same generated arguments. Its interpreter makes several calls of its own for each call of the program it runs, so the driver is built with `--depth`, which lets its calls nest deeper than the 10000 the programs it runs are allowed:

```
veree build --target c --depth 1000000 selfhost/veree.vr   # once, with Rust
selfhost/veree build examples/gcd.vr                      # from then on, Veree only
selfhost/veree run examples/fib.vr
selfhost/veree build --depth 1000000 selfhost/veree.vr     # it builds itself, to the same C
```

The Rust `veree` can hand every command to it: with `VEREE_DRIVER=veree` set, `veree` builds selfhost/veree.vr the first time (about a minute), keeps the binary in `~/.cache/veree` (or `VEREE_CACHE`), and runs it with the command line, input and exit code passed through. A change to any source under selfhost/, or a new Rust `veree`, makes it build again.

```
export VEREE_DRIVER=veree
veree check examples/gcd.vr     # the first command builds the driver in Veree, then runs it
veree run examples/fib.vr       # from then on it starts at once
```

Its errors are Rust's, word for word: the same codes, messages, hints and places, drawn as the Rust `veree` draws them, and after a syntax error it goes on and reports the rest of the file's syntax errors, the same ones in the same order. The tests in crates/veree-cli/tests/driver.rs compare the two on every file in the repository, and on the golden programs with mistakes put in.

### Standard library

The standard library is written in Veree and built into the compiler; `use std.text` loads it from there, in any folder. Every public function has `ensures` or `examples`, the library's own tests run its examples and property tests, and `std.math` is at `@level proved` and proves completely (a program that uses it does not need Z3 to build).

| Module | Functions |
| --- | --- |
| `std.collections` | `filled(value, n)` (`n` copies), `Map[K, V]`, hashed, keys in the order they were first set (`new`, `len`, `has`, `get`, `get_or`, `set`, `remove`, `keys`), `Set[T]` (`new`, `len`, `has`, `add`, `remove`, `items`) |
| `std.crypto` | `hmac_sha256`, `hmac_verify`, `hkdf_extract`, `hkdf_expand`, `pbkdf2_sha256`, `ct_equal`; `std.crypto_sha256`: `sha256`; `std.crypto_aead`: `seal` and `open` (ChaCha20-Poly1305); `std.crypto_encoding`: `hex`, `base64` and back. Bytes are `[i64]`. **Not audited**, and its first comment says how far it runs in constant time |
| `std.http` | `get(url)`, `post(url, kind, body)` (a `Reply` with `status`, `head`, `body`), `header(&reply, name)`, `parse(text)`; `Server.listen(address)`, `Server.listen_tls(address, certificate, key)`, `server.next()` (a `Request` with `verb`, `path`, `head`, `body`, `header(name)`), answered with `Request.page(r, status, html)`, `Request.text` or `Request.json` |
| `std.json` | `parse(text)` (a `Json` value, or what is wrong with the line and column), `write(&j)`, `get(&j, key)`, `at(&j, i)`, `count(&j)`, `as_text`, `as_i64`, `as_f64`, `as_bool`; whole numbers stay exact, and text from a document stays `Untrusted` |
| `std.markdown` | `to_html(text)`: the HTML of a Markdown text from anywhere, as `Html`; nothing in the text can become a tag, an attribute or a link that runs code. No tables, raw HTML or reference links |
| `std.math` | `abs`, `min`, `max`, `clamp`, `sign`, `gcd` |
| `std.regex` | `Regex.compile(pattern)`, then `is_match`, `find`, `find_all`, `split`, `replace`, each also for text from outside (`_untrusted`); a match takes time in proportion to the text whatever the pattern, so there are no back-references or look-around |
| `std.sort` | `sorted(xs, before)`: a stable merge sort; `before(a, b)` says whether `a` has to come before `b` |
| `std.sql` | SQLite databases through the `sqlite3` program: `query(path, &statement)` (`Rows` with `len` and `get(row, column)`), `transaction(path, &statements)` (all or none), `render`; a `Statement` is the program's own `Sql` with `?` where each `Value` goes, so no value can change what it does |
| `std.text` | `starts_with`, `ends_with`, `find`, `contains`, `split`, `replace`, `trim`, `repeat`, `character(code)` (the character with this number in Unicode, if there is one) |

```veree
use std.text

fn main():
    for part in text.split("a, b ,c", ","): print(text.trim(part))
```

examples/tally.vr reads a small table with `std.text` and `std.math`; examples/word_count.vr counts words with a `Map`, and examples/anagrams.vr uses arrays as keys (any value `==` compares has `.hash()`). examples/settings.vr writes settings as text and proves that they are read back unchanged; examples/endings.vr cuts endings off file names and proves that no character is cut in two.

### Editors

[editors/vscode](editors/vscode) is an extension for VS Code: colors, errors as you save, the layout of `veree fmt`, the names in scope, and a command that proves the file. It has been tested outside VS Code only.

### No slop

Code that checks can still be code nobody should ship. `veree check` also rejects unused variables, parameters, pattern bindings, imports and private functions (counting from `main` and `pub`, so two dead functions that call each other are still dead), empty bodies, function bodies copied from another function, private functions that only pass their arguments on and are called once, comments that only repeat the next line, and a `pub fn` with neither `ensures` nor `examples:` (unless its purpose is an effect, such as printing):

```
[V0144] Error: this comment only repeats the next line
 5 │     # the total of the items
   │ Help: remove it, or say why the code does what it does
```

In a `@level sketch` file these are warnings, so a draft can be run before it is finished. There, `todo()` stands for code not written yet: it has any type, stops the program with a clear message if it is reached, and `veree prove` reports it with an input that reaches it.

### C and Python libraries

An `extern` block declares functions of a C library, with contracts. `requires` is proved at each call, `trusted` is checked as the program runs, and `veree trust` lists all that rests on C:

```
extern "m":
    header "math.h"

    pure fn hypot(x: f64, y: f64) -> f64:
        trusted result >= 0.0
```

Such a program is built with `veree build --target c` (`--link-dir` and `--include-dir` say where other libraries are); the other targets and `veree run` refuse it. There are no callbacks, structs by value or varargs. If a C function takes a length, tie it to the text or array with a `requires`: nothing else keeps C from reading past the end. See examples/c_library.vr.

`std.python` calls whatever is installed for a `python3` or a virtual environment: `python.call("statistics", "median", [list])` gives a `Json` value or the exception as an `Err`. A function that wants raw bytes needs a step that makes them first, such as `binascii`, `unhexlify`. See examples/python_library.vr.

### Web apps

`veree new --web my_site` creates a small web app with routes, a form, a table in SQLite, a theme and tests that need no network. The framework is `std.web` and the modules beside it, all proved. An app is data and a `match`: routes lead to the cases of your own type, so a route without a handler does not compile, and layout, components, theme, error pages, headers, limits and sessions are values you replace:

```
var app = web_app.app(routes())
app.theme = my_theme()
app.on_error = fn(p: web_app.Problem) -> web.Reply: my_error_page(p)
```

Unless you say otherwise by name, forms carry a token against forgery, sessions are signed cookies, redirects stay on your site, and pages allow no inline scripts. docs/WEB.md is the guide, examples/web_notes an app with a login, a table and a JSON API. Pages cannot yet call the server from the browser without a script of your own, and uploads are not supported.

### Packages

A `veree.toml` next to the main file names the package and its dependencies, each a folder with its own `veree.toml`. A dependency may use only the effects its user lists, so a library that starts printing or running forever cannot slip into a build:

```toml
[package]
name = "receipt"
version = "0.1.0"

[deps]
currency = { path = "../currency" }            # pure
log = { path = "../log", effects = ["io"] }    # may print
```

`veree publish` compares a package's specs with its last release, the way `veree diff` does, and picks the version: removing a public function, weakening an `ensures` or strengthening a `requires` (decided by Z3) needs a major bump, a new public function a minor one, and changed bodies a patch.

`use currency.cents` reads `cents.vr` from the `currency` folder. If `currency` starts printing, `veree check` stops with "package `currency` 1.5.0 uses the effect `io`, which veree.toml does not allow", and `veree approve currency io` allows it.

Packages also come from git repositories. There is no central registry:

```
veree add web https://example.com/veree-web      # the newest version tag
veree add log git@example.com:me/log.git --tag v1.2.0
veree approve log io                             # what `veree add` said it needs
veree fetch --locked                             # get what veree.lock names, for example in CI
veree update
```

Commit `veree.toml` and `veree.lock`, which holds each package's commit and the SHA-256 of its files. Nothing of a package runs when it is added.

### Errors as data

```
$ veree check --json err_null.vr
[
  {
    "code": "V0100",
    "kind": "unknown_name",
    "message": "unknown name `null`",
    "at": "err_null.vr:2:13",
    "span": { "start": 23, "end": 27, "line": 2, "column": 13 },
    "hint": "Veree has no null; a missing value is `None` of an `Option[T]`, so give the type: `let x: Option[i64] = None`"
  }
]
```

Codes are stable: V00xx for lexing and parsing, V01xx for checking, V02xx for formatting, V03xx for proofs and spec strength. The full list is in `crates/veree-diagnostics/src/codes.rs`.

## How it is built

```
source ─▶ lexer ─▶ parser ─▶ AST ─▶ checker ─▶ typed AST ─┬─▶ interpreter
                              │                            ├─▶ C generator ─▶ cc
                              └─▶ formatter                └─▶ prover ─▶ z3
```

One crate per stage, each a plain function from input to output: `veree-lexer`, `veree-parser`, `veree-fmt`, `veree-check`, `veree-interp`, `veree-codegen-c`, `veree-codegen-wasm`, `veree-codegen-js`, `veree-codegen-native`, `veree-prove`, `veree-explain`, `veree-export`. ASTs live in arenas addressed by typed IDs, and every node has a span. The `veree-cli` crate is the `veree` binary and holds the golden tests.

The interpreter defines the semantics, and the C backend must match it exactly. The C code evaluates in strict left-to-right order, uses checked arithmetic with no undefined behavior, and prints floats with the same shortest-round-trip algorithm. It frees arrays by the ownership the checker finds, with no garbage collector: an array is freed when the local that owns it goes out of scope without having moved it, when the field or element holding it is replaced, or after a call it was lent to as a temporary (examples/rolling.vr makes and frees a window per reading). Built with AddressSanitizer, every golden program and example runs as in the interpreter, and `leaks` finds nothing left in tests/golden/free. Strings, cells and channels are counted, and freed with their last user (decisions 286 and 293).

## Tests

```sh
cargo test                                  # everything
cargo clippy --all-targets -- -D warnings   # must be clean
cargo insta review                          # accept intended golden changes
```

- **Golden tests** (`tests/golden/`): token dumps, ASTs and formatter output, checker errors (one file per rule), and program output, including one file per runtime trap.
- **Differential test** (`crates/veree-cli/tests/differential.rs`): every program in `tests/golden/run/` and `examples/` runs under the interpreter, as compiled C, as WebAssembly and as JavaScript (both under Node.js), and as native code, with and without `--proved`. Stdout, stderr and the exit code must be identical. The Node.js comparisons are skipped if `node` is not installed, the native one off arm64.
- **Formatter tests**: formatting twice equals formatting once, and every example is already formatted.
- **Proof tests** (`tests/golden/prove/`): one program whose every check is proved, and one per kind of goal that fails, each with a single possible counterexample. A soundness test requires that no fully proved program in `tests/golden/run/` or `examples/` traps at runtime. They skip if Z3 is not installed.

## Contributing

[CONTRIBUTING.md](CONTRIBUTING.md) says how to set up, what a change needs, and what to do about a mistake in the prover; [SECURITY.md](SECURITY.md) what to report privately.

## Docs

- [docs/SPEC.md](docs/SPEC.md): the full language specification
- [docs/PHASE1.md](docs/PHASE1.md): the subset built in phase 1
- [docs/PLAN.md](docs/PLAN.md): milestones and the long-term plan
- [docs/DECISIONS.md](docs/DECISIONS.md): every design decision and its reason
- [docs/ITERATING.md](docs/ITERATING.md): checklist for adding or changing a language feature
- [docs/REPORT.md](docs/REPORT.md): what works, how it is checked, and what does not work yet
