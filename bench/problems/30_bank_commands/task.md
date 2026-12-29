# Bank commands

Write a complete program (`fn main()`) that keeps one bank balance, starting at 0, and reads a command from each line of the standard input until the input ends. For every line it prints exactly one line:

| line | effect | prints |
| --- | --- | --- |
| `balance` | none | `balance N` where `N` is the balance |
| `deposit N` | adds `N` to the balance | `ok` |
| `withdraw N` | subtracts `N` from the balance | `ok`, or `error: insufficient funds` when `N` is more than the balance (the balance is unchanged then) |

`N` is what comes after the first space; it must be accepted by `to_i64()` and be above 0, otherwise print `error: bad amount` and change nothing. Any other line (an unknown word, a missing space, `balance` followed by anything, an empty line) prints `error: unknown command`. A line `deposit` or `withdraw` without a space after it is an unknown command. Amounts never overflow in the tests.

Example: the input lines `deposit 50`, `withdraw 70`, `withdraw 20`, `balance` give

```
ok
error: insufficient funds
ok
balance 30
```

Text read with `read_line()` is untrusted: you can compare it with `==`, measure it, read its bytes, slice it and call `to_i64()` on it, but you cannot pass it to the functions of `std.text` (see the guide).
