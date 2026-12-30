# Parse a number

Turn text into an integer without ever stopping the program: every mistake is a value.

```
type ParseError = Empty or BadChar(at: i64) or TooLong

fn parse_number(s: Str) -> Result[i64, ParseError]
```

Define `ParseError` exactly as written. `parse_number(s)`:

- An optional single `-` sign comes first, then one or more ASCII digits. There is no `+` sign and no spaces.
- `Err(Empty)` when `s` is empty or is only a `-`.
- `Err(BadChar(at: i))` where `i` is the byte index of the first character that is not allowed (a second `-`, a letter, a space, ...). The first problem found from the left wins, but `Empty` takes priority when there is nothing after the sign.
- `Err(TooLong)` when there are more than 18 digits (leading zeros count as digits). This is checked only when every character is valid.
- Otherwise `Ok(n)`.

Examples: `parse_number("42")` is `Ok(42)`, `parse_number("-7")` is `Ok(-7)`, `parse_number("")` is `Err(Empty)`, `parse_number("12a")` is `Err(BadChar(at: 2))`, `parse_number("--1")` is `Err(BadChar(at: 1))`.
