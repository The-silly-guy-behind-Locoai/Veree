# Word statistics

```
fn count_words(s: Str) -> i64
fn longest_word(s: Str) -> Str
fn word_lengths(s: Str) -> [i64]
```

A *word* is a maximal run of characters that are neither a space nor a line feed (`"\n"`). Any number of separators (including none at the start or the end) may sit between words. The text is ASCII.

- `count_words(s)` is the number of words.
- `longest_word(s)` is the longest word; when several have the same length, the first one. It is `""` when there are no words.
- `word_lengths(s)` lists the length of each word, in order.

Examples: `count_words("  two   words ")` is `2`, `longest_word("ab cd efg hi")` is `"efg"`, `longest_word("ab cd")` is `"ab"`, `word_lengths("a bb\nccc")` is `[1, 2, 3]`.

You may use the standard library (see the guide).
