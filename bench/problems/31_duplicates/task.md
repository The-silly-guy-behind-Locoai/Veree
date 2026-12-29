# Duplicates and counts

The standard library module `std.collections` has `Set[T]` and `Map[K, V]` (see the guide).

```
fn first_duplicate(xs: &[i64]) -> Option[i64]
fn count_distinct(xs: &[i64]) -> i64
fn most_common(words: &[Str]) -> Option[Str]
```

- `first_duplicate(xs)` is `Some(x)` for the first position (from the left) whose value already appeared earlier in the array, `None` when all values are different.
- `count_distinct(xs)` is the number of different values.
- `most_common(words)` is the word that appears most often; when several words share the highest count, the one that appears first in `words`. It is `None` for an empty array.

Examples: `first_duplicate(&[3, 1, 4, 1, 5, 3])` is `Some(1)` (the second `1` comes before the second `3`), `count_distinct(&[1, 1, 2])` is `2`, `most_common(&["b", "a", "a", "b"])` is `Some("b")`.
