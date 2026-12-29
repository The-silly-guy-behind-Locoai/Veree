# Sum of a comma-separated line

```
fn sum_fields(line: Str) -> Result[i64, Str]
```

`line` holds integers separated by commas, such as `"4, 8,15"`. Spaces and tabs around a number are allowed and ignored. Return `Ok` of their sum.

When a field is not an integer (an empty field, letters, a decimal point, ...), return `Err("bad number: {field}")`: the text `bad number: ` followed by the trimmed field. Report the first bad field from the left. An empty `line` counts as one empty field, so it is `Err("bad number: ")`. Sums never overflow in the tests.

Examples: `sum_fields("4, 8,15")` is `Ok(27)`, `sum_fields("7")` is `Ok(7)`, `sum_fields("1,,2")` is `Err("bad number: ")`, `sum_fields("1, x2 ,3")` is `Err("bad number: x2")`.

A field is an integer when `to_i64()` accepts it: for text `t`, `t.to_i64()` is `Option[i64]`.
