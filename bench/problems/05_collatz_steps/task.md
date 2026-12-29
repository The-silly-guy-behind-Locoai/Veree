# Collatz steps

```
fn collatz_steps(n: i64) -> i64
```

Start from `n` and repeat: if the number is even, halve it; otherwise multiply it by 3 and add 1. Return how many steps it takes to reach 1. `n` is between 1 and 1000000 (every such start reaches 1 in fewer than 1000 steps and stays below 10^12).

Examples: `collatz_steps(1)` is `0`, `collatz_steps(6)` is `8` (6, 3, 10, 5, 16, 8, 4, 2, 1), `collatz_steps(27)` is `111`.
