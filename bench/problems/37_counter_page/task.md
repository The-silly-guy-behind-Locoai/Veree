# A bounded counter page

Write a page: a `view App()` (the page starts at `App`) that shows a number and three buttons. Keep the view's header and its `invariant` line exactly as given; `veree prove` must prove that no click can break the invariant (and every other check of your program).

```
view App():
    state count = 0
    invariant 0 <= count <= 10
```

The page must show, in this order:

1. the text `Count: N` where `N` is the current `count`;
2. a button `Increase`: adds 1 to `count`, unless `count` is already 10 (then nothing happens);
3. a button `Decrease`: subtracts 1, unless `count` is already 0 (then nothing happens);
4. a button `Reset`: sets `count` back to 0.

The three buttons are always on the page. Layout (`column`, `row`, `gap`, styles) is up to you and is not tested; the texts, their order and the behaviour are. Buttons and texts are written like this: `button "Label" on click: count += 1` and `text "Count: {count}"`.
