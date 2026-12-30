# Settings file

```
type Setting:
    key: Str
    value: Str

fn parse_setting(line: Str) -> Result[Setting, Str]
fn parse_settings(text: Str) -> Result[[Setting], Str]
```

Define `Setting` exactly as written.

`parse_setting(line)` reads `key = value`. Split at the **first** `=`; the key and the value each lose the spaces and tabs at their ends (the value may contain further `=` signs and inner spaces).

- No `=` in the line: `Err("missing =")`.
- Empty key (after trimming): `Err("empty key")`.
- A key with a character other than a letter, a digit or `_`: `Err("bad key: {key}")` with the trimmed key.
- Otherwise `Ok(Setting(key: key, value: value))`. The value may be empty.

`parse_settings(text)` reads many lines separated by `"\n"`. Blank lines (only spaces and tabs) and comment lines (the first non-blank character is `#`) are skipped. Every other line goes through `parse_setting`; the first error is returned as `Err("line N: " + message)`, that is `"line {n}: {message}"`, where `n` counts from 1 over **all** lines, skipped ones included. When there are no errors, return the settings in order.

Examples: `parse_setting("port = 8080")` is `Ok(Setting(key: "port", value: "8080"))`; `parse_setting("a = b = c")` is `Ok(Setting(key: "a", value: "b = c"))`; `parse_setting("x y = 1")` is `Err("bad key: x y")`; `parse_settings("# c\n\nname = veree\nbad")` is `Err("line 4: missing =")`.
