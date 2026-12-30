# A list page with a limit

Write a page, `view App()`, for a list of at most 5 items. Keep the view's header, its two states and its `invariant` line exactly as given; `veree prove` must prove that no click or typing can break the invariant.

```
fn no_items() -> [Str]:
    []

view App():
    state items = no_items()
    state draft = ""
    invariant items.len <= 5
```

(`no_items` is there because an empty array `[]` has no type of its own in a `state` line: write `no_items()` wherever you need an empty list, including in `Clear`.)

The page shows, in this order:

1. the text `Items: N`, `N` being how many items there are;
2. a text field labelled `New item` bound to `draft` (`input "New item" bind: draft`);
3. a button `Add`: when `draft` is not empty and there are fewer than 5 items, it appends `draft` to `items` and empties `draft`; otherwise nothing happens;
4. one text per item, in order, showing the item (`for i in 0..items.len:` then `text items[i]`);
5. a button `Clear`: removes all the items (it leaves `draft` alone).

Layout is up to you. (A field's value is part of what is tested: the text typed and not yet added stays in the field.)
