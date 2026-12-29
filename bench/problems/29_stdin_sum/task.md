# Sum the numbers on the input

Write a complete program (`fn main()`) that reads lines from the standard input until the input ends and adds up the integers on them.

- A line that is empty is ignored.
- A line that `to_i64()` accepts is a number: add it up and count it.
- Any other line (letters, spaces around a number, a decimal point, ...) is printed as `skipped: ` followed by the line, exactly as it was read, and is not counted.
- At the end print two lines: `numbers: N` (how many numbers) and `total: S` (their sum). Sums never overflow in the tests.

The input has no particular last line: the last line may or may not end with a line feed.

Example: for the input lines `10`, `abc`, `-4`, ` 5`, `7` the output is

```
skipped: abc
skipped:  5
numbers: 3
total: 13
```

(Input read with `read_line()` is untrusted text; see the guide for what you can do with it.)
