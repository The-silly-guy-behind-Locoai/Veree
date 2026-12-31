# Veree for AI agents

Read this file to learn Veree, then write it. Veree (files end in `.vr`) has Python-like layout, Rust-like ownership, and contracts that a prover checks. It is too new for you to know from training, and it is **not** Python or Rust: do not guess a method or a form that is not shown here. The compiler is strict and its errors say what to write instead, so check early and often.

- Every ` ```veree ` sample below is run by a test and compiles as shown.
- Complete programs: `examples/`. The library's source, with its contracts: `crates/veree-std/std/`. The full design: `docs/SPEC.md` (parts of it are not built yet).
- To change the **compiler** rather than write Veree, read `CLAUDE.md` first.

## Work in this loop

```sh
veree fmt file.vr           # put the file in the one accepted layout (check fails without it)
veree check --json file.vr  # syntax, names, types, ownership, effects, unused code
veree test file.vr          # examples, test blocks, and random calls against each `ensures`
veree run file.vr a b       # run it, here with the arguments a and b
veree prove file.vr         # prove with Z3 that no runtime check can fail (--json too)
```

If there is no `veree` command, run `cargo build --release` here and use `target/release/veree`.

Exit codes: 0 fine, 1 the program has errors, 2 wrong usage, 101 the program stopped at a runtime check. An error looks like this; fix the place in `at` as `hint` says, and check again, since a syntax error can hide later ones:

```json
{
  "code": "V0011",
  "message": "Veree has no `while` loop",
  "at": "a.vr:3:5",
  "hint": "`for` is the only loop: `for cond:` repeats while cond is true, `for:` repeats forever"
}
```

More tools: `veree context file.vr NAME` prints the specs you need to use NAME, without bodies. `veree names file.vr LINE:COLUMN` lists the names in scope. `veree explain file.vr` says the contracts in English. `veree check --strength file.vr` finds contracts too weak to catch a bug. `veree check --explore file.vr` looks for results that depend on the order of tasks. `veree new folder` starts a package.

Never weaken a contract, delete a test, or add an `unsafe:` block just to make an error go away. If a contract is wrong, say so.

## The language in one program

```veree
type Item:
    name: Str
    cents: i64
    count: i64

type Discount = NoDiscount or Percent(rate: i64)

impl Item:
    fn total(self) -> i64: self.cents * self.count

# The price of all items after the discount.
fn price(items: &[Item], discount: Discount) -> i64:
    var sum = 0
    for item in items: sum += item.total()
    match discount:
        NoDiscount: sum
        Percent(rate): sum - sum * rate / 100

fn find(items: &[Item], name: Str) -> Option[Item]:
    for item in items:
        if item.name == name: return Some(item)
    None

fn main():
    var items = [Item(name: "tea", cents: 350, count: 2)]
    items.push(Item(name: "cup", cents: 900, count: 1))
    print("total {price(&items, Percent(rate: 10))}")
    match find(&items, "cup"):
        Some(item): print("{item.name} costs {item.cents}")
        None: print("no cup")
    let size = if items.len > 5: "big"
    else: "small"
    print(size)
```

```output
total 1440
cup costs 900
small
```

## What differs from Python and Rust

| Do not write | Write |
| --- | --- |
| `while c:`, `loop` | `for c:`, `for:` |
| `for _ in 0..n`, `range(n)` | `for i in 0..n` (`i` may stay unused) |
| `a + b` on text, `f"{x}"`, `str(x)` | `"{a}{b}"` |
| `len(xs)`, `xs.len()` | `xs.len` (but `m.len()` on a `Map` or `Set`) |
| `a & b`, `a << n` | `a.bit_and(b)`, `a.shift_left(n)` |
| `return x` as the last line | `x`: a block's last expression is its value (`veree fmt` removes the `return`) |
| `x.unwrap()`, `x?`, `if let` | `match x:`, or `x is Some` |
| `_` in a `match` on your own type | every variant |
| `match` on a number or text | `if` / `elif` / `else` |
| `Point(1, 2)` | `Point(x: 1, y: 2)` |
| tuples, `let (a, b) = ...` | a struct |
| `let x = 1`, then `let x = 2` or `x = 2` | another name, or `var x = 1` |
| `x /= 2`, `x++` | `x = x / 2`, `x += 1` |
| `&&`, `\|\|`, `!x`, `True`, `null` | `and`, `or`, `not x`, `true`, `None` |
| `s[i]` | `s[i..i + 1]`, or `s.byte(i)` for a number from 0 to 255 |
| `print(a, b)`, `print(xs)`, `"{point}"` | one value: a number, `bool` or `Str`; print fields one by one |
| `try` / `except`, `panic` | give a `Result`, and `match` it |
| `xs.pop()` as a statement | `let last = xs.pop()`, then use it |

## Values and types

- `i64` (integer literals), `i32`, `f64` (literals like `1.5`), `bool`, `Str`, `()`, `[T]`, `Option[T]`, `Result[T, E]`, structs and sum types.
- Nothing converts by itself. `i64(x)` and `f64(x)` widen an `i32`; `x.try_into[i32]()` gives an `Option[i32]`. An `i64` cannot become an `f64`.
- Overflow, division by zero and a bad index **stop the program**; they never wrap. `/` truncates toward zero, and `%` has the sign of the left side.
- Bits have methods, not operators: `a.bit_and(b)`, `bit_or`, `bit_xor`, `a.bit_not()`, `a.shift_left(n)`, `shift_right` (keeps the sign), `shift_right_zeros`, `a.count_ones()`.
- `==` works on everything except floats: use `a.near(b, 0.001)`. Comparisons chain: `0 <= i < n`.
- An empty array needs a type: `var xs: [i64] = []`. There is no `[0; n]`: use `collections.filled(0, n)`.
- An `Option` or `Result` that is ignored is an error.
- `if` and `match` are expressions, and all their branches have one type. `()` is the arm that does nothing: `None: ()`.
- Text is UTF-8: `s.len` and positions count **bytes**. Write `\{` for a brace. `s.to_i64()` gives an `Option[i64]`. `Str.join(parts, ", ")` joins an array.

## Ownership

An array has one owner, and so has a struct or sum type that holds one. Numbers, `Str` and plain structs are copied.

- `let b = a`, or passing `a` to a parameter `xs: [T]`, **moves** it: `a` is gone.
- `xs: &[T]` lends it to read, `xs: &mut [T]` to change. The caller writes `f(&xs)` or `f(&mut xs)`, also when `xs` is itself a borrowed parameter.
- `a.clone()` copies. `for x in xs` does not move `xs`. Prefer `&` over `.clone()`.
- Methods take `self` or `&mut self`; a function in an `impl` without `self` is called `Type.f(...)`.

```veree
type Stack[T]:
    items: [T]

impl Stack[T]:
    fn new() -> Stack[T]: Stack(items: [])

    fn put(&mut self, x: T): self.items.push(x)

    fn take(&mut self) -> Option[T]: self.items.pop()

fn add_all(stack: &mut Stack[i64], xs: &[i64]):
    for x in xs: stack.put(x)

fn main():
    var stack: Stack[i64] = Stack.new()
    let xs = [1, 2, 3]
    add_all(&mut stack, &xs)
    print(stack.take() == Some(3))
    print(xs.len)
```

```output
true
3
```

## Functions, effects and unused code

- `pub` functions list exactly their effects after `!`; private functions list none, and are inferred. A function without effects is pure.

| Effect | Comes from |
| --- | --- |
| `io` | `print`, `eprint`, `read_line`, `program_args`, `exit` |
| `fs`, `proc`, `net` | files, other programs, the network |
| `rand`, `clock` | `random(lo, hi)` (below `hi`), `now()` (milliseconds since 1970) |
| `task` | using `Shared`, `Channel` and locks |
| `diverge` | a `for:` or `for cond:` loop without `decreases` |

- A `pub` function without effects needs an `ensures` or `examples:`.
- An unused variable, parameter, `use` line or private function is an error. So are comments that only repeat the code, functions with the same body, and private helpers that only pass a call on.
- `todo()` marks unfinished code, and only a file whose first line is `@level sketch` may hold it.
- Function values: `fn(x: i64) -> i64: x * k` is one expression, and pure. Its type is `fn(i64) -> i64`.
- Generics: `fn first[T](xs: &[T]) -> Option[T]`. Traits: `trait Show:`, `impl Show for Point:` and `fn describe[T: Show](x: T) -> Str`.

```veree
pub fn squares(n: i64) -> [i64]:
    requires 0 <= n <= 1000
    ensures result.len == n
    examples: squares(3) == [0, 1, 4]
    var out: [i64] = []
    for i in 0..n:
        invariant out.len == i
        out.push(i * i)
    out

pub fn apply(xs: &[i64], f: fn(i64) -> i64) -> [i64]:
    examples: apply(&[1, 2], fn(x: i64) -> i64: x + 1) == [2, 3]
    var out: [i64] = []
    for x in xs: out.push(f(x))
    out

pub fn show(xs: &[i64]) ! io:
    for x in xs: print(x)

test "squares grow":
    let xs = squares(10)
    for i in 1..10: assert xs[i] > xs[i - 1]

fn main():
    let k = 100
    show(&apply(&squares(3), fn(x: i64) -> i64: x + k))
```

```output
100
101
104
```

A test may take random inputs, `test "sorted twice" (xs: [i64]):`, or `(seed: i64)`; a failure prints the smallest input it finds and the command that repeats it. `@tag("slow")` and `@skip("why")` go on the line before. Tests see files in memory, a fixed clock and fixed random numbers, and neither programs nor the network. `assert` calls only pure functions: `let` the result of others first.

## Contracts and proofs

Contracts are the first lines of a function, before `examples:`. They are checked on every run, and `veree prove` shows that they, and every overflow, division and index, can never fail.

- `requires P`: what callers must make true. `ensures P`: what the function promises; `result` is its value, and `old(x)` is `x` at the start.
- `invariant P`: first lines of a loop. The prover knows **only** this about what the loop changes: bound every counter and sum, and say what holds for the part done.
- `decreases e`: a number that shrinks and stays at least 0, so that a `for cond:` loop or a recursion ends.
- `assert P` anywhere. In contracts: `forall i in a..b: P`, `exists i in a..b: P`, `P implies Q`.

When a proof fails, `hint` gives values for which it fails. If they are possible, fix the code or add a `requires`. If they are not, an invariant is missing.

```veree prove
pub fn find_sorted(xs: &[i64], wanted: i64) -> Option[i64]:
    requires forall i in 0..xs.len: forall j in i..xs.len: xs[i] <= xs[j]
    ensures result is None implies (forall i in 0..xs.len: xs[i] != wanted)
    var lo = 0
    var hi = xs.len
    for lo < hi:
        invariant 0 <= lo <= hi <= xs.len
        invariant forall i in 0..lo: xs[i] < wanted
        invariant forall i in hi..xs.len: xs[i] > wanted
        decreases hi - lo
        let mid = lo + (hi - lo) / 2
        if xs[mid] == wanted: return Some(mid)
        if xs[mid] < wanted: lo = mid + 1
        else: hi = mid
    None

pub fn sum(xs: &[i64]) -> i64:
    requires xs.len <= 1000
    requires forall i in 0..xs.len: 0 <= xs[i] <= 1000
    ensures 0 <= result <= 1000 * xs.len
    var total = 0
    for i in 0..xs.len:
        invariant 0 <= total <= 1000 * i
        total += xs[i]
    total

fn main():
    print(find_sorted(&[1, 4, 9], 4) == Some(1))
    print(sum(&[1, 2, 3]))
```

```output
true
6
```

The first line of a file may set its level: `@level sketch` (unfinished code only warns), `checked` (the default), `proved` (it builds only if everything is proved) or `certified` (Lean checks the proofs again).

## Types that rule out mistakes

```veree
type UserId = distinct i64

type Percent = i64 where 0 <= self <= 100

type km = unit

type h = unit

type Account:
    owner: UserId
    pin: Secret[i64]

# A transfer that has begun must end in exactly one `finish`.
@linear
type Transfer:
    cents: i64

impl Transfer:
    fn finish(t: Transfer): print("moved {t.cents}")

fn main():
    let account = Account(owner: UserId(7), pin: Secret(4821))
    print(account.owner.raw)
    print(account.pin.ct_eq(4821))
    let battery: Percent = 80
    print(battery + 5)
    let distance: f64[km] = 120.0
    let time: f64[h] = 1.5
    print(distance / time)
    let t = Transfer(cents: 500)
    Transfer.finish(t)
```

```output
7
true
85
80.0 km/h
moved 500
```

## Text from outside

What comes from input, files, programs and the network is `Untrusted[Str]`. You can compare it, slice it, read its bytes, call `.to_i64()`, print it and put it in text (which is then untrusted too). It cannot go where a `Str` is wanted. It becomes safe in one way for each use:

| To make | Use |
| --- | --- |
| HTML | `Html.escape(x)` |
| SQL | a value in `sql.Statement` (best), or `Sql.quote(x)` |
| a word of a shell command | `ShellArg.quote(x)` |
| a path | `SafePath.check(x)`, an `Option` |

Text with an `Html` in it is `Html`, and the kinds do not mix. `Html("<br>")` is for text you wrote yourself, and `.raw` gives the text to print. `Untrusted(s)` passes a `Str` where untrusted text is wanted.

```veree
# The lines of a file as an HTML list.
pub fn listing(path: Str) -> Result[Html, Str] ! fs:
    match read_file(path):
        Err(why): Err(why)
        Ok(text):
            var items: [Html] = []
            var start = 0
            for i in 0..text.len:
                if text.byte(i) == 10:
                    items.push("<li>{Html.escape(text[start..i])}</li>")
                    start = i + 1
            Ok("<ul>{Str.join(items, "")}</ul>")

fn main():
    match write_file("notes.txt", "tea & milk\n<b>\n"):
        Ok: ()
        Err(why):
            eprint(why)
            exit(1)
    match listing("notes.txt"):
        Ok(html): print(html.raw)
        Err(why): eprint(why)
    match run_program("echo", ["hi"], ""):
        Ok(done): print("code {done.code}, said {done.out.len} bytes")
        Err(why): eprint(why)
```

```output
<ul><li>tea &amp; milk</li><li>&lt;b&gt;</li></ul>
code 0, said 3 bytes
```

`read_line()` gives `Option[Untrusted[Str]]`, and `None` at the end of the input. `program_args()` gives `[Str]`.

## The standard library

`use std.json` at the top, then `json.parse(...)`. `use` brings in the module, never single names. Read the source for the rest.

| Module | Holds |
| --- | --- |
| `std.text` | `starts_with`, `ends_with`, `find`, `contains`, `split`, `replace`, `trim`, `repeat`: on `Str` only |
| `std.math` | `abs`, `min`, `max`, `clamp`, `sign`, `gcd`: on `i64` only |
| `std.collections` | `Map[K, V]`, `Set[T]`, `filled(value, n)` |
| `std.json` | `parse`, `write`, `get`, `at`, `count`, `as_text`, `as_i64`, `as_f64`, `as_bool`; the type `Json` |
| `std.regex` | `Regex.compile(p)`, then `is_match`, `find`, `find_all`, `split`, `replace`; each has an `_untrusted` form |
| `std.sort` | `sorted(xs, before)`: `before(a, b)` says whether `a` must come before `b`; equal ones keep their order |
| `std.http` | `get(url)`, `post(url, kind, body)`; `Server.listen(address)`, `listen_tls` |
| `std.sql` | SQLite: `query(path, &statement)`, `transaction(path, &statements)` (needs the `sqlite3` program) |
| `std.web`, `std.web_app` and others | a web framework: start with `veree new --web folder` and read docs/WEB.md |
| `std.python` | `call(module, function, args)`, `batch(steps)`: Python libraries, with `Json` values |
| `std.markdown` | `to_html(text)`, safe for untrusted text |
| `std.crypto` | HMAC, HKDF, PBKDF2, `ct_equal`; also `std.crypto_sha256`, `std.crypto_aead` and `std.crypto_encoding` (hex, base64) |

```veree
use std.collections
use std.json
use std.regex

fn main():
    var ages: collections.Map[Str, i64] = collections.Map.new()
    ages.set("ann", 41)
    ages.set("bo", ages.get_or("ann", 0) + 1)
    for name in ages.keys(): print("{name} {ages.get_or(name, 0)}")
    match json.parse(Untrusted("\{\"tags\": [\"a\", \"b\"]\}")):
        Err(why): eprint(why)
        Ok(doc):
            match json.get(&doc, "tags"):
                Some(tags): print(json.count(&tags))
                None: print("no tags")
    match regex.Regex.compile("[0-9]+"):
        Err(why): eprint(why)
        Ok(re): print(re.replace("a1b22", "#"))
```

```output
ann 41
bo 42
2
a#b#
```

A web server must answer every request exactly once, or it does not compile. Answering uses the request up, so read what you need from it first:

```veree
use std.http

fn answer(r: http.Request) -> Result[(), Str]:
    let path = r.path
    if path == "/": http.Request.page(r, 200, Html("<h1>Hello</h1>"))
    else: http.Request.text(r, 404, "nothing at {path}\n")

fn main():
    match http.Server.listen("127.0.0.1:8080"):
        Err(why): eprint(why)
        Ok(server):
            for:
                match server.next():
                    Err(why):
                        eprint(why)
                        break
                    Ok(request):
                        match answer(request):
                            Ok: ()
                            Err(why): eprint(why)
```

## Tasks

`spawn:` works only inside `scope:`, which waits for its tasks. A task cannot change the variables around it: use a `Shared[T]` cell with a `Lock`, or a `Channel[T]` for arrays. `receive()` never waits; read a channel after its `scope:`.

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

```output
16
```

## Web pages

`veree build --target web app.vr` writes `app.html`, starting at `view App():`. Only handlers change a `state`. `veree prove` shows that no click or typed text breaks an `invariant`.

```veree prove
style card:
    padding: 16
    background: "#ffffff"

view Stars(count: i64):
    requires 0 <= count <= 5
    for i in 0..count: text "star {i + 1}"

view App():
    state count = 0
    state name = ""
    invariant 0 <= count <= 5
    column(gap: 8, style: card):
        input "Your name" bind: name
        text "Hello, {name}"
        if count < 5:
            button "More" on click: count += 1
        Stars(count: count)
```

A view writes `state items = none()` with a helper `fn none() -> [Str]: []`, since an empty array has no type there.

## Modules and packages

`use stats.summary` in the main file loads `stats/summary.vr` from the folder of the main file. That file starts with `module stats.summary`, and only its `pub` items can be used, as `summary.Summary` and `summary.f(x)`. A package has a `veree.toml`:

```toml
[package]
name = "receipt"
version = "0.1.0"

[deps]
currency = { path = "../currency" }
```

A dependency may have no effects until `veree approve currency fs` allows one. Leave that decision to the person you work for. `veree add NAME SOURCE [--tag T]` adds a package from a git address or a folder; there is no online package registry. Never edit `veree.lock` or `.veree/` by hand, and run `veree fetch` when a command reports V0165.

## C libraries

```
extern "m":
    header "math.h"

    pure fn hypot(x: f64, y: f64) -> f64:
        trusted result >= 0.0
```

Only `veree build --target c` can build such a program. A `type File` in the block is an opaque pointer, and linear: hand it to the extern function that closes it. Text from C is `Option[Untrusted[Str]]`. Do not add an `extern` without asking: nothing proves what is behind it.

## Macros

`macro square(x) = x * x` is called `square!(n + 1)`; arguments are syntax, not text. `macro fn` runs at compile time. Prefer a function: see `examples/macros.vr` and `examples/code_macros.vr` when one is not enough.

## Build

`veree build --target T file.vr`, where T is `c`, `js`, `wasm`, `wasi`, `web`, `native` or `llvm`. The program does the same on each of them as in `veree run`. `--proved` leaves out the checks that the prover showed can never fail.

## Before you say it is done

1. `veree fmt`, `veree check` and `veree test` pass.
2. `veree prove` passes, or you say which checks are not proved and why.
3. Each `pub` function without effects says what it promises: an `ensures` that a wrong body would break.
4. You report what you ran and what it said, and nothing you did not run.
