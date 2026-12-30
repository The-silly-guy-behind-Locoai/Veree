# Position of the largest

Return the index of a largest element of `xs`. When several elements are equally large, return the first of them.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn argmax(xs: &[i64]) -> i64:
    requires xs.len > 0
    ensures 0 <= result < xs.len
    ensures forall j in 0..xs.len: xs[j] <= xs[result]
```

Examples: `argmax(&[3, 9, 2])` is `1`, `argmax(&[5, 5, 1])` is `0`, `argmax(&[-4])` is `0`.
