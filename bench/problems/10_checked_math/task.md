# Checked arithmetic

Integer overflow stops a Veree program, so code that handles untrusted numbers must check first and report the problem as a value.

```
fn checked_add(a: i64, b: i64) -> Option[i64]
fn checked_div(a: i64, b: i64) -> Result[i64, Str]
fn checked_sum(xs: &[i64]) -> Option[i64]
```

- `checked_add(a, b)` is `Some(a + b)`, or `None` when the sum does not fit in an `i64`. It must never overflow itself, whatever `a` and `b` are.
- `checked_div(a, b)` is `Ok(a / b)` (the quotient truncates toward zero). It is `Err("division by zero")` when `b` is 0 and `Err("overflow")` when the quotient does not fit (only the smallest `i64` divided by -1).
- `checked_sum(xs)` adds all elements, in order, and is `None` as soon as a partial sum would not fit. The sum of no elements is `Some(0)`.

The largest `i64` is 9223372036854775807 and the smallest is `-9223372036854775807 - 1` (write it that way: the literal 9223372036854775808 does not fit).

Examples: `checked_add(1, 2)` is `Some(3)`, `checked_add(9223372036854775807, 1)` is `None`, `checked_div(7, -2)` is `Ok(-3)`, `checked_div(1, 0)` is `Err("division by zero")`.
