# Leap year

```
fn is_leap(year: i64) -> bool
```

A year is a leap year when it is divisible by 4, except years divisible by 100, which are not, except years divisible by 400, which are. `year` is at least 1.

Examples: `is_leap(2024)` is `true`, `is_leap(1900)` is `false`, `is_leap(2000)` is `true`, `is_leap(2023)` is `false`.
