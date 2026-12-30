# Clamp every element

Return a new array of the same length where each element of `xs` is moved into the range from `lo` to `hi`: values below `lo` become `lo`, values above `hi` become `hi`, the others stay.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn clamp_all(xs: &[i64], lo: i64, hi: i64) -> [i64]:
    requires lo <= hi
    ensures result.len == xs.len
    ensures forall i in 0..xs.len: lo <= result[i] <= hi
    ensures forall i in 0..xs.len: lo <= xs[i] <= hi implies result[i] == xs[i]
```

Examples: `clamp_all(&[-5, 3, 12], 0, 10)` is `[0, 3, 10]`, `clamp_all(&[], 1, 2)` is `[]`.
