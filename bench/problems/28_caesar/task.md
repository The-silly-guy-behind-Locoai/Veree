# Caesar cipher

```
fn caesar(s: Str, shift: i64) -> Str
```

Move every ASCII letter `shift` places forward in the alphabet, wrapping around from `z` to `a` (and `Z` to `A`); upper and lower case stay as they are, and every other character is copied unchanged. `shift` may be negative or larger than 26 (between -1000 and 1000). The text is ASCII.

Veree has no way to turn a number into a character, so build the result from pieces of text: for example slices of the string `"abcdefghijklmnopqrstuvwxyz"`.

Examples: `caesar("abc", 1)` is `"bcd"`, `caesar("xyz", 3)` is `"abc"`, `caesar("Hello, World!", 13)` is `"Uryyb, Jbeyq!"`, `caesar("abc", -1)` is `"zab"`.
