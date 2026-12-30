# Integer square root

Return the largest `r` with `r * r <= n`. Hint for the proof: the result never exceeds 1000, and Z3 reasons about products better when the loop condition says so itself.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn isqrt(n: i64) -> i64:
    requires 0 <= n <= 1000000
    ensures result * result <= n
    ensures n < (result + 1) * (result + 1)
```

Examples: `isqrt(0)` is `0`, `isqrt(15)` is `3`, `isqrt(16)` is `4`, `isqrt(1000000)` is `1000`.
