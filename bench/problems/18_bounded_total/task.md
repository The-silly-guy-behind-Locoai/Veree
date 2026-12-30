# Total of bounded numbers

Return the sum of all the numbers in `xs`. They are all between 0 and 1000 and there are at most 1000 of them, which is what keeps the sum from overflowing.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn bounded_total(xs: &[i64]) -> i64:
    requires xs.len <= 1000
    requires forall i in 0..xs.len: 0 <= xs[i] <= 1000
    ensures 0 <= result <= 1000 * xs.len
```

Examples: `bounded_total(&[1, 2, 3])` is `6`, `bounded_total(&[])` is `0`.
