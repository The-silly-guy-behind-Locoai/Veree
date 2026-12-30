# A three-step wizard

Write a page with a progress bar view and an `App` that uses it. Keep both headers, the `requires` lines of `Progress` and the `invariant` of `App` exactly as given; `veree prove` must prove the whole page: no click can leave the invariant, and `Progress` is only ever used with values its `requires` allows.

```
view Progress(part: i64, whole: i64):
    requires 0 <= part <= whole
    requires 0 < whole <= 1000
    text "{part * 100 / whole}%"

view App():
    state step = 1
    invariant 1 <= step <= 3
```

`Progress` is complete as shown (copy it). `App` shows, in this order:

1. the text `Step N of 3` (`N` is `step`);
2. a `Progress` with `part: step` and `whole: 3`;
3. a button `Back` that subtracts 1 from `step`, **only when `step` is above 1**;
4. a button `Next` that adds 1 to `step`, **only when `step` is below 3**;
5. the text `Finished`, only when `step` is 3.

A view is used like a function with named arguments: `Progress(part: step, whole: 3)`. Layout is up to you.
