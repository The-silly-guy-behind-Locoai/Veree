# A generic pair

```
type Pair[A, B]:
    first: A
    second: B

fn swap[A, B](p: Pair[A, B]) -> Pair[B, A]
fn map_both(p: Pair[i64, i64], f: fn(i64) -> i64) -> Pair[i64, i64]
fn larger(p: Pair[i64, i64]) -> i64
```

Define `Pair` exactly as written.

- `swap` exchanges the two fields: `swap(Pair(first: 1, second: "a"))` is `Pair(first: "a", second: 1)`.
- `map_both` applies the function value `f` to both fields.
- `larger` is the larger of the two numbers.

A function value is written `fn(x: i64) -> i64: x * 10` and called like any function: `f(3)`.

Example: `map_both(Pair(first: 1, second: 2), fn(x: i64) -> i64: x * 10)` is `Pair(first: 10, second: 20)`.
