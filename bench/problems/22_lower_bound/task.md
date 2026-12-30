# Lower bound by binary search

`xs` is sorted in non-decreasing order. Return the position of the first element that is at least `target`, or `xs.len` when there is none. Use binary search: halve the range `lo..hi` at each step.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn lower_bound(xs: &[i64], target: i64) -> i64:
    requires forall i in 0..xs.len: forall j in i..xs.len: xs[i] <= xs[j]
    ensures 0 <= result <= xs.len
    ensures forall i in 0..result: xs[i] < target
    ensures forall i in result..xs.len: xs[i] >= target
```

Examples: `lower_bound(&[1, 3, 3, 8], 3)` is `1`, `lower_bound(&[1, 3, 3, 8], 4)` is `3`, `lower_bound(&[1, 3, 3, 8], 9)` is `4`, `lower_bound(&[], 5)` is `0`.
