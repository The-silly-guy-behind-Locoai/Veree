# Remove a value

Return a new array with the elements of `xs` that are not equal to `v`, in their original order.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn remove_value(xs: &[i64], v: i64) -> [i64]:
    ensures result.len <= xs.len
    ensures forall i in 0..result.len: result[i] != v
```

Examples: `remove_value(&[1, 2, 1, 3], 1)` is `[2, 3]`, `remove_value(&[4, 4], 4)` is `[]`, `remove_value(&[], 9)` is `[]`.
