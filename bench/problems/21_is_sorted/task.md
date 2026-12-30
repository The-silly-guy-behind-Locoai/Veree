# Is it sorted?

Return `true` when the elements of `xs` are in non-decreasing order (equal neighbours are fine), `false` otherwise. An array of 0 or 1 elements is sorted.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn is_sorted(xs: &[i64]) -> bool:
    ensures result implies forall i in 0..xs.len - 1: xs[i] <= xs[i + 1]
    ensures not result implies exists i in 0..xs.len - 1: xs[i] > xs[i + 1]
```

Examples: `is_sorted(&[1, 2, 2, 5])` is `true`, `is_sorted(&[3, 1])` is `false`, `is_sorted(&[])` is `true`.
