# Traffic light

```
type Light = Red or Green or Yellow

fn next(l: Light) -> Light
fn seconds(l: Light) -> i64
fn after(l: Light, steps: i64) -> Light
fn cycle_seconds() -> i64
```

Define `Light` exactly as written.

- `next` follows the cycle Red, Green, Yellow, Red, ...
- `seconds` is how long a light stays on: Red 30, Green 25, Yellow 5.
- `after(l, steps)` is the light reached by calling `next` `steps` times from `l`. `steps` is at least 0 (and at most 4000000000000, so do not count one step at a time).
- `cycle_seconds()` is the total time of one full cycle, computed from the three durations (60).

Examples: `next(Red)` is `Green`, `next(Yellow)` is `Red`, `seconds(Green)` is `25`, `after(Red, 4)` is `Green`.
