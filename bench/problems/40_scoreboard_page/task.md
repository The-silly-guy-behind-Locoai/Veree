# A scoreboard

Write the function `leader` and a page `App` that uses it. Keep the signature of `leader`, and the header and the three `invariant` lines of `App`, exactly as given; `veree prove` must prove that no click can break an invariant.

```
pub fn leader(home: i64, away: i64) -> Str:
    requires 0 <= home <= 99 and 0 <= away <= 99
    examples:
        leader(3, 1) == "Home leads by 2"
        leader(1, 2) == "Away leads by 1"
        leader(2, 2) == "Level"

view App():
    state home = 0
    state away = 0
    invariant 0 <= home <= 99
    invariant 0 <= away <= 99
    invariant home + away <= 150
```

(Keep the `examples:` block of `leader` too: a `pub fn` needs `examples:` or an `ensures`. Write the body after it.)

- `leader` is `"Home leads by D"` when `home > away`, `"Away leads by D"` when `away > home` (`D` is the difference), and `"Level"` otherwise.
- `App` shows, in this order: the text `Home: H`, the text `Away: A`, the text `leader(home, away)`, and three buttons.
- `Home +1` adds 1 to `home`, but only if that keeps `home <= 99` and `home + away <= 150`; otherwise nothing happens.
- `Away +1` does the same for `away`.
- `Reset` sets both back to 0.

Layout is up to you.
