# Sum of odd numbers

Return the sum of the first `n` odd numbers, `1 + 3 + 5 + ...` (`n` terms; the sum of no terms is 0). The contract below says what the result is.

Keep the signature, the `requires` and the `ensures` lines **exactly** as given below: the grader compares them with the original and a solution that changes them does not count. Write the body, and add the `invariant` (and `decreases`) lines the proof needs. `veree prove` must prove every check of your program (no overflow, no out-of-bounds index, every `ensures`). Your answer must behave correctly too: the contract alone does not say everything.

```
pub fn odd_sum(n: i64) -> i64:
    requires 0 <= n <= 1000
    ensures result == n * n
```

Examples: `odd_sum(0)` is `0`, `odd_sum(1)` is `1`, `odd_sum(4)` is `16`.
