# The Veree guide

Veree is a small language with Python-like layout, Rust-like ownership, and contracts that a prover (`veree prove`, using Z3) can check. You will write Veree programs that a compiler checks, runs and sometimes proves. Read this guide fully: Veree differs from Python and Rust in small ways that the compiler enforces strictly.

## How to answer

- Answer with the complete program text in **one** ` ```veree ` code block. Everything the task asks for goes in it: the types, the functions, the views.
- Unless the task says "write a complete program", do **not** write `fn main()`: the grader adds its own tests (if you write one, it is removed).
- Keep names, parameter types, return types and contracts exactly as the task gives them. Contract lines the task marks as fixed must stay word for word.
- The layout is rewritten by `veree fmt` before grading, so spacing does not matter, but the program must pass `veree check`, which also rejects **unused** things (see "Rules the checker enforces").
- Use only what this guide shows. Veree is not Python or Rust, and guessing a method that is not listed here fails to compile.

## The basics

Blocks are indented by 4 spaces (no tabs). `#` starts a comment. There are no semicolons, no parentheses around conditions, no `return` at the end of a function: **a block's last expression is its value**.

```veree
fn double(x: i64) -> i64: x * 2

fn describe(n: i64) -> Str:
    if n < 0: "negative"
    elif n == 0: "zero"
    else: "positive"

fn main():
    print(double(21))
    print(describe(-5))
```

```output
42
negative
```

- `if` / `elif` / `else` is an expression (every branch gives a value of the same type). `if c: x` on one line, `else: y` on the next.
- `let x = 1` is immutable; `var x = 1` can be changed with `x = 2`, `x += 1`, `x -= 1`, `x *= 2`. There is **no** `/=`, `%=`, `++`.
- A name cannot be declared twice in a function (no shadowing).
- `return` is only for leaving early (`return x` inside an `if`, a loop, a `match` arm). `return` as the last line is an error: just write the value.
- A function with no result has no `-> ...`. `print(x)` prints one value and a line break; it takes one argument of type `i32`, `i64`, `f64`, `bool` or `Str`.

### Types and numbers

`i64` (default for integer literals), `i32`, `f64` (default for decimal literals, written `1.5`, `2.0`), `bool`, `Str`, arrays `[T]`, `Option[T]`, `Result[T, E]`. There are **no tuples**.

- Operators: `+ - * / %`, `== != < <= > >=`, `and or not`. A chain such as `0 <= x < 10` is allowed. Integer `/` truncates toward zero (`-7 / 2` is `-3`, `-7 % 3` is `-1`).
- Integer overflow, division by zero and an index out of range **stop the program** with an error; they never wrap. `-9223372036854775807 - 1` is the smallest `i64` (the literal 9223372036854775808 does not exist).
- No implicit conversions: `i32 + i64`, `i64 * f64`, `i64 + 1.5` are errors. `i64(x)` widens an `i32`, `f64(x)` widens an `i32`; **an `i64` cannot be turned into an `f64`**. Narrowing is `x.try_into[i32]()`, which gives an `Option[i32]`.
- `f64` values cannot be compared with `==` or `!=` (also inside structs and arrays). Use `a.near(b, 0.0001)`, or `<` and `>`.

```veree
fn main():
    let a: i32 = 7
    print(i64(a) * 3)
    print(f64(a) / 2.0)
    let b = 300
    match b.try_into[i32]():
        Some(v): print(v)
        None: print("too big")
    print((0.1 + 0.2).near(0.3, 0.000001))
```

```output
21
3.5
300
true
```

## Loops

`for` is the only loop.

```veree
fn main():
    var total = 0
    for i in 0..5: total += i
    var n = 27
    for n > 1: n = n / 2
    for x in [10, 20]: total += x
    for:
        total += 1
        if total > 40: break
    print(total)
```

```output
41
```

- `for i in a..b` counts from `a` up to `b - 1` (`b` excluded). When `b < a` it does nothing.
- `for cond:` repeats while `cond` holds; `for:` repeats until `break`. `continue` and `break` work as usual.
- `for x in xs` visits each element of an array. The loop variable must have a real name: `_` is not allowed (`for i in 0..n` with `i` unused is fine).

## Text

`Str` is UTF-8 text. There is no character type, `+` does not join strings, and the only way to build text is **interpolation**: `"x is {x}"`, where `{...}` may hold any expression of type `i32`, `i64`, `f64`, `bool` or `Str` (not arrays, structs or options). Write a literal brace as `\{`.

- `s.len` is the length **in bytes** (a field: no parentheses). `s.byte(i)` is the byte at `i` as a number from 0 to 255 (`a` is 97, `A` is 65, `0` is 48, space is 32, `-` is 45, newline is 10).
- `s[a..b]` is the text between byte `a` and `b - 1`; `s[a..]` and `s[..b]` work too. The bounds must be inside the text and on character boundaries (for ASCII text, anywhere).
- `a == b` compares text. `Str.join(parts, ", ")` joins an array of `Str` with a separator. `Str.from_bytes(bytes)` makes text of an array of byte values: an `Option[Untrusted[Str]]`, `None` if they are not valid UTF-8. `s.to_i64()` gives an `Option[i64]`: `Some(n)` only for an optional `-` and digits, nothing else (not `+5`, not ` 5`, not `1.5`, not an empty text).
- To make text from characters, join pieces: slices of a text you already have, such as `"abc"[1..2]`.

```veree
fn shout(name: Str, times: i64) -> Str:
    var parts: [Str] = []
    for i in 0..times: parts.push("{name}{i}")
    Str.join(parts, "!")

fn main():
    print(shout("ab", 3))
    let s = "hello"
    print(s[1..3])
    print(s.byte(0))
    print("12".to_i64() == Some(12))
    print("brace \{ ok")
```

```output
ab0!ab1!ab2
el
104
true
brace { ok
```

## Arrays and ownership

An array is written `[1, 2, 3]` and has the type `[i64]`. `xs.len` is its length, `xs[i]` reads, `xs[a..b]` is a **copy** of a part. An empty array needs its type: `var xs: [i64] = []`. Arrays compare with `==`. Arrays of arrays (`[[i64]]`) and of structs work.

- `var` arrays change: `xs.push(v)` appends, `xs[i] = v` replaces. `xs.pop()` removes the last element and gives an `Option` (which must be used: `match` it, or bind it with `let`).
- Arrays have one owner. `let b = a` or passing `a` to a function **moves** it: `a` cannot be used afterwards. Use `a.clone()` for a copy, `&a` to lend it read-only (parameter type `&[i64]`), `&mut a` to lend it for changes (parameter type `&mut [i64]`, and `a` must be a `var`). A struct that holds an array moves the same way. Numbers, `Str`, bools and enums are copied freely. `for x in xs` does not move `xs`.
- A parameter `xs: &[i64]` is read inside like an array (`xs.len`, `xs[i]`), and a call passes `&xs` or a literal `&[1, 2]`.
- Without `&`, an array parameter takes the array away from the caller.

```veree
fn total(xs: &[i64]) -> i64:
    var t = 0
    for x in xs: t += x
    t

fn double_all(xs: &mut [i64]):
    for i in 0..xs.len: xs[i] *= 2

fn main():
    var xs = [1, 2, 3]
    double_all(&mut xs)
    print(total(&xs))
    let copy = xs.clone()
    xs.push(7)
    print(copy.len + xs.len)
    let last = xs.pop()
    print(last == Some(7))
```

```output
12
7
true
```

## Structs, enums, `match`, `Option`, `Result`

```veree
type Point:
    x: i64
    y: i64

type Shape = Circle(radius: f64) or Rect(width: f64, height: f64) or Empty

impl Point:
    fn origin() -> Point: Point(x: 0, y: 0)

    fn moved(self, dx: i64) -> Point: Point(x: self.x + dx, y: self.y)

fn area(s: Shape) -> f64:
    match s:
        Circle(radius): 3.0 * radius * radius
        Rect(width, height): width * height
        Empty: 0.0

fn first_even(xs: &[i64]) -> Option[i64]:
    for x in xs:
        if x % 2 == 0: return Some(x)
    None

fn halve(n: i64) -> Result[i64, Str]:
    if n % 2 != 0: Err("odd: {n}")
    else: Ok(n / 2)

fn main():
    let p = Point.origin().moved(5)
    print(p.x)
    print(area(Rect(width: 2.0, height: 4.0)))
    match first_even(&[3, 5, 8]):
        Some(v): print(v)
        None: print("no even number")
    match halve(7):
        Ok(v): print(v)
        Err(message): print(message)
    print(Circle(radius: 1.0) is Circle)
```

```output
5
8.0
8
odd: 7
true
```

- Structs and enum variants are always built with **named fields**: `Point(x: 1, y: 2)`, `Circle(radius: 1.0)`; a variant without fields is just its name (`Empty`). Fields are read with `p.x`; a `var` struct field can be assigned (`p.x = 3`, `items[i].qty += 1`).
- `impl Type:` holds methods. `fn f(self, ...)` is called `value.f(...)`; a function without `self` is called `Type.f(...)`; `&mut self` lets a method change `self`.
- `match` must list every variant; **`_` is not allowed** on your own enums (list them all). An arm is `Pattern: expression`, or `Pattern:` followed by an indented block. Patterns bind fields by name (`Rect(width, height)`); a variant with fields may also be written without them (`Circle:`). `match` can be the last expression of a function. You cannot match on numbers or text (use `if` / `elif`).
- `Option[T]` is `Some(x)` or `None`; `Result[T, E]` is `Ok(x)` or `Err(e)`. There is no `unwrap`, no `?`: use `match`, or `x is Some` / `x is None` / `r is Ok` / `r is Err` to test. An `Option` or `Result` that you ignore is an error. Errors are values: never write code that stops the program on bad input.
- Values of these types compare with `==` (`first_even(&[2]) == Some(2)`).
- Generic types and functions: `type Pair[A, B]:` with fields `first: A`, `second: B`; `fn swap[A, B](p: Pair[A, B]) -> Pair[B, A]:`. A copy of a generic array element is `xs[i].clone()`. `impl Queue[T]:` writes methods for a generic type.
- Function values: `fn(x: i64) -> i64: x * 2` is a value of type `fn(i64) -> i64`; call it like `f(3)`.
- Traits: `trait Shape:` lists `fn area(self) -> i64`; `impl Shape for Square:` provides them; `fn total[T: Shape](xs: &[T]) -> i64:` may call `x.area()`.

```veree
trait Named:
    fn name(self) -> Str

type Dog:
    age: i64

impl Named for Dog:
    fn name(self) -> Str: "dog aged {self.age}"

fn greet[T: Named](x: T) -> Str: "hello {x.name()}"

fn main():
    print(greet(Dog(age: 3)))
    let add = fn(a: i64) -> i64: a + 10
    print(add(5))
```

```output
hello dog aged 3
15
```

## Rules the checker enforces

`veree check` reports **errors** for all of these, so avoid them:

- A local variable, parameter, `use` line, or **private function that is never used** (`V0142`). Remove helpers you do not call. A `let` that you never read is an error too. (Loop variables may be unused.)
- A `pub fn` without effects must have `ensures` or an `examples:` block (`V0147`). Make a function `pub` only when the task shows `pub fn`; otherwise leave it private.
- A `pub fn` must list its effects after `!` (for example `pub fn show(x: i64) ! io:` when it prints); private functions need nothing. Loops with no `decreases` are effect `diverge`; the proof tasks forbid it, so give such loops a `decreases`.
- Assigning to a `let`, using a moved array, ignoring an `Option`, an incomplete `match`, `_` in a `match` on your own enum, mixing `i32`/`i64`/`f64`.
- `while`, `x++`, `&&`, `||`, `!x`, `?:`, `null`, `True`/`False`, `f"..."`, `len(xs)`, `xs.len()`, `str(x)`, `range(n)`, a missing `:`, tuples, positional struct construction `Point(1, 2)`.

Common mistakes coming from Python or Rust, and what to write:

| You wrote | Write |
| --- | --- |
| `while c:` | `for c:` |
| `a + b` on strings, `f"{x}"`, `str(x)` | `"{a}{b}"` |
| `xs.len()`, `len(xs)` | `xs.len` |
| `x.unwrap()`, `x?`, `if let` | `match x:` with `Some(v)` and `None` |
| `for _ in 0..n` | `for i in 0..n` |
| `let x = 1` then `x = 2` | `var x = 1` |
| `x /= 2` | `x = x / 2` |
| `let (a, b) = ...`, `(1, 2)` | a struct or two variables |
| `Point(1, 2)` | `Point(x: 1, y: 2)` |
| `_ => ...` on your own enum | list every variant |
| `return x` as the last line | just `x` |
| `i64` as an index into `f64` math, `f64(n)` of an `i64` | keep numbers integers, or use `i32` and `f64(x)` |
| `print(xs)`, `print(point)`, `"{xs}"` | print the fields; only numbers, bools and `Str` print |
| `s[i]` to get a character | `s[i..i + 1]` or `s.byte(i)` |
| `let ys = xs` and then using `xs` | `xs.clone()` or lend `&xs` |
| `xs.pop()` as a statement | `let last = xs.pop()` and use it |

The compiler's answers are precise; each of these programs is rejected, with the code shown:

```veree-error V0011
fn main():
    var i = 0
    while i < 3:
        i += 1
    print(i)
```

```veree-error V0107
type Light = Red or Green

fn code(l: Light) -> i64:
    match l:
        Red: 1
        _: 2

fn main(): print(code(Red))
```

```veree-error V0135
fn size(xs: [i64]) -> i64: xs.len

fn main():
    let xs = [1, 2]
    print(size(xs))
    print(xs.len)
```

```veree-error V0142
fn unused(x: i64) -> i64: x + 1

fn main(): print(1)
```

```veree-error V0147
pub fn double(x: i64) -> i64: x * 2
```

```veree-error V0110
fn main():
    let a: i32 = 1
    let b: i64 = 2
    print(a + b)
```

```veree-error V0103
fn main():
    let xs = [1, 2]
    print("{xs}")
```

```veree-error V0112
fn main():
    var xs: [i64] = []
    xs.push(1)
    xs.pop()
    print(xs.len)
```

```veree-error V0111
fn main():
    let n = 3
    print(f64(n))
```

```veree-error V0010
fn main():
    for _ in 0..3:
        print(1)
```

```veree-error V0113
fn main():
    let x = 1
    let x = 2
    print(x)
```

## Contracts and proofs

A function may start with contract lines (before anything else): `requires P` (what callers must guarantee), `ensures P` (what the result satisfies). In `ensures`, `result` is the returned value and `old(x)` is the value of `x` on entry. Inside contracts: `forall i in a..b: P`, `exists i in a..b: P`, `P implies Q`, `and`, `or`, `not`, chains like `0 <= x < n`, and `xs.len`, `xs[i]`. `examples:` is an indented list of boolean expressions run by `veree test`. All contracts are also checked while the program runs.

`veree prove` uses Z3 to show **statically** that no check can fail: every `ensures`, every integer overflow, every division, every index, every loop invariant. A proof needs the right bounds in `requires` (so sums cannot overflow) and **loop invariants**: the first lines of a loop body.

- `invariant P` says what holds at the start of every iteration (and when the loop ends). Z3 knows nothing else about variables the loop changes, so the invariant must say everything the later code needs: bounds of the counters, what has been done for `0..i`, how the accumulators relate to `i`.
- For `for i in a..b:` Z3 knows `a <= i < b` inside the body. After the loop the invariant holds with `i` equal to `b`.
- `decreases e` (a number that gets smaller and stays at least 0) proves a `for cond:` loop ends; without it the function has the effect `diverge`.
- Overflow is a check too: a loop that adds needs an invariant that bounds the sum (`invariant 0 <= total <= 1000 * i`).
- Invariants are only for loops; `old(...)` is only for `ensures`. A proof about an array that the loop builds uses `out.len == i` and `forall j in 0..i: ...` about `out[j]`.
- A product of two variables is hard for Z3; bound the variables first, and put bounds in the loop condition itself when a check on the condition must hold (`for r < 1000 and (r + 1) * (r + 1) <= n:`).

```veree prove
pub fn count_below(xs: &[i64], limit: i64) -> i64:
    requires xs.len <= 1000
    ensures 0 <= result <= xs.len
    var n = 0
    for i in 0..xs.len:
        invariant 0 <= n <= i
        if xs[i] < limit: n += 1
    n

pub fn first_zero(xs: &[i64]) -> i64:
    ensures 0 <= result <= xs.len
    ensures forall j in 0..result: xs[j] != 0
    var at = 0
    for at < xs.len and xs[at] != 0:
        invariant 0 <= at <= xs.len
        invariant forall j in 0..at: xs[j] != 0
        decreases xs.len - at
        at += 1
    at

fn main():
    print(count_below(&[1, 5, 9], 6))
    print(first_zero(&[3, 0, 4]))
```

```output
2
1
```

When a proof fails the message names the check and often gives a counterexample (`it fails when n = 0; at the start of an iteration, s = ...`): add an invariant that rules that state out, or a `requires` bound. A failure reported at a loop condition may really mean that an invariant is not preserved by the body. A check that fails at run time shows as `runtime error ... ensures of ... failed` or `invariant failed`.

### Proof patterns

1. **Counting or summing** over `for i in 0..xs.len`: bound the accumulator by `i` (`invariant 0 <= n <= i`, or `invariant total == i * i`), and put a bound on the inputs in `requires` so that the largest possible sum fits in an `i64`.
2. **Searching** for a position or the best element: the invariant says the answer so far is valid for the part already seen (`invariant forall j in 0..i: best <= xs[j]` together with `invariant best == xs[at]`).
3. **Building an array** `out` with `push`: `invariant out.len == i` (or `<= i`) and a `forall j in 0..out.len: ...` fact about what was pushed. The same fact must hold for each branch that pushes.
4. **Early `return` inside a loop**: the invariant describes the elements before `i`; the code after the loop then knows all of them.
5. **Binary search**: `invariant 0 <= lo <= hi <= xs.len`, one invariant per side saying what is known about the part left and right of the open range, and `decreases hi - lo`; compute `mid = lo + (hi - lo) / 2`.

```veree prove
pub fn min_of(xs: &[i64]) -> i64:
    requires xs.len > 0
    ensures forall j in 0..xs.len: result <= xs[j]
    ensures exists j in 0..xs.len: result == xs[j]
    var best = xs[0]
    var at = 0
    for i in 1..xs.len:
        invariant 0 <= at < i
        invariant best == xs[at]
        invariant forall j in 0..i: best <= xs[j]
        if xs[i] < best:
            best = xs[i]
            at = i
    best

pub fn doubled(xs: &[i64]) -> [i64]:
    requires xs.len <= 100
    requires forall i in 0..xs.len: -1000 <= xs[i] <= 1000
    ensures result.len == xs.len
    ensures forall i in 0..xs.len: result[i] == 2 * xs[i]
    var out: [i64] = []
    for i in 0..xs.len:
        invariant out.len == i
        invariant forall j in 0..i: out[j] == 2 * xs[j]
        out.push(2 * xs[i])
    out

fn main():
    print(min_of(&[3, 9, 2]))
    print(doubled(&[1, 2]).len)
```

```output
2
2
```

The proof tasks give you the contract; the grader checks that you kept it, runs your program on hidden tests, and runs `veree prove`. A solution that proves but returns wrong results fails the tests, and one that is right but unproved fails the proof.

## The standard library

Add `use std.text`, `use std.math` or `use std.collections` at the top, then call `text.split(...)`, `math.max(...)`. A `use` line whose module you do not use is an error.

- `std.text`: `starts_with(s, prefix)`, `ends_with(s, suffix)`, `find(s, needle) -> Option[i64]`, `contains(s, needle)`, `split(s, sep) -> [Str]` (the separator must not be empty; `split("a,,b", ",")` is `["a", "", "b"]`), `replace(s, from, to)`, `trim(s)` (spaces, tabs, line breaks at both ends), `repeat(s, n)`.
- `std.math` (all on `i64`): `abs`, `min`, `max`, `clamp(x, lo, hi)`, `sign`, `gcd`. `abs` needs `x >= -9223372036854775807`.
- `std.collections`: `Set[T]` with `Set.new()`, `s.add(x)`, `s.has(x)`, `s.remove(x)`, `s.len()`, `s.items() -> [T]`; `Map[K, V]` with `Map.new()`, `m.set(k, v)`, `m.get(k) -> Option[V]`, `m.get_or(k, default)`, `m.has(k)`, `m.remove(k)`, `m.len()`, `m.keys() -> [K]` (in the order the keys were first added). Declare them with a type: `var seen: collections.Set[i64] = collections.Set.new()`. They cannot hold floats. `collections.filled(value, n)` is an array of `n` copies.

```veree
use std.collections
use std.text

fn main():
    var seen: collections.Set[Str] = collections.Set.new()
    for word in text.split("to be or not to be", " "): seen.add(word)
    print(seen.len())
    var count: collections.Map[Str, i64] = collections.Map.new()
    count.set("a", count.get_or("a", 0) + 1)
    print(count.get_or("a", 0))
    print(text.trim("  pad  ").len)
```

```output
4
1
3
```

## Programs, input and untrusted text

A complete program has `fn main():`. `print` writes a line. `read_line()` gives the next line of the standard input without its line break as `Option[Untrusted[Str]]`, and `None` at the end of the input. Text that comes from outside is `Untrusted[Str]`: you can **compare it with `==`, measure `.len`, read `.byte(i)`, slice `[a..b]`, interpolate it, print it and call `.to_i64()`**, but you cannot pass it where a `Str` is needed (not to `std.text` functions). Scan its bytes and slice it instead. HTML text from it must go through `Html.escape`: text with an `Html` value in it, like `"<li>{Html.escape(line)}</li>"`, is `Html` too, and `.raw` is its text, for printing. `Html("<br>")` makes one from text you wrote.

```veree
fn comma_at(line: Untrusted[Str]) -> Option[i64]:
    for i in 0..line.len:
        if line.byte(i) == 44: return Some(i)
    None

fn main():
    var sum = 0
    for:
        match read_line():
            None: break
            Some(line):
                match comma_at(line):
                    None: print("no comma: {line}")
                    Some(i):
                        match line[i + 1..].to_i64():
                            Some(n): sum += n
                            None: print("bad number")
    print("sum {sum}")
```

Files, programs, the network, the clock and random numbers exist in Veree but **tasks never allow them**; a solution that uses them is refused without being run.

## Effects of public functions

A function that prints has the effect `io`. A private function needs nothing; a `pub fn` must say it: `pub fn log(x: i64) ! io:`. Pure `pub fn`s write nothing after the signature, and need `ensures` or `examples:`.

```veree
pub fn clamp_nonneg(x: i64) -> i64:
    ensures result >= 0
    examples:
        clamp_nonneg(-3) == 0
        clamp_nonneg(4) == 4
    if x < 0: 0
    else: x

pub fn report(x: i64) ! io: print("value {x}")

fn main(): report(clamp_nonneg(-9))
```

## Pages: `view`

A page is made of `view` declarations; the page starts at `view App():`. `veree prove` proves that no click or typed text can break a view's `invariant`.

```veree prove
view Meter(level: i64):
    requires 0 <= level <= 10
    text "Level {level}"

view App():
    state level = 0
    state note = ""
    invariant 0 <= level <= 10
    column(gap: 8):
        Meter(level: level)
        input "Note" bind: note
        text "Note: {note}"
        row(gap: 8):
            button "Up" on click:
                if level < 10: level += 1
            if level > 0:
                button "Down" on click: level -= 1
        for i in 0..level: text "star {i}"
```

- Layout elements: `column(gap: 8):` and `row(gap: 8):` with an indented list of children (`gap` is optional: plain `column:` works). Leaves: `text expr` (a `Str` expression such as `"Count: {n}"` or a `Str` variable), `button "Label" on click: handler`, `input "Label" bind: state_name` (a text field tied to a `Str` state; each typed character updates it). A handler is one statement after the colon, or an indented block; it may assign states (`n += 1`, `items.push(x)`, `name = ""`) and run `if`, but nothing else (no printing, no calling functions with effects).
- `state n = 0` declares a state with its first value (`state s = ""`). **An empty array has no type here: declare a helper `fn none() -> [Str]:` returning `[]` and write `state items = none()`**, and `items = none()` to empty it.
- `invariant P` lines (after the states) say what always holds of the states; the prover checks that the first values and every handler keep them, using the conditions of the `if`s around the button (a button inside `if level > 0:` may assume `level > 0`) and the `requires` lines of the view. A handler that could break an invariant needs a guard: `if level < 10: level += 1`.
- A view's `requires` lines are what callers must guarantee; a call writes named arguments, `Meter(level: level)`, and the prover shows the `requires` hold there.
- `if cond:` and `for i in a..b:` / `for x in xs:` work among the children. Strings are plain text and are escaped for you.
- Styles are optional and are not needed for the tasks.
