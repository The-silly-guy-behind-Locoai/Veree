# A bounded queue

```
type Queue[T]:
    items: [T]
    capacity: i64

impl Queue[T]:
    fn new(capacity: i64) -> Queue[T]
    fn push(&mut self, x: T) -> bool
    fn pop(&mut self) -> Option[T]
    fn len(self) -> i64
    fn drain(&mut self) -> [T]
```

Define the type and the five functions exactly with these names and types. It is a first-in first-out queue holding at most `capacity` values (`capacity` is at least 0).

- `Queue.new(capacity)` is an empty queue.
- `push(x)` adds `x` at the back and returns `true`, unless the queue already holds `capacity` values: then it changes nothing and returns `false`.
- `pop()` removes and returns the front value as `Some(v)`, or `None` when empty.
- `len()` is how many values it holds.
- `drain()` removes every value and returns them in the order they would have been popped.

Hints from the guide: a method that changes the queue takes `&mut self`; to give a copy of a generic value out of an array write `xs[i].clone()`; `self.items = []` needs the type to be known, which it is here because `items` is declared `[T]`.

Example: with `var q: Queue[i64] = Queue.new(2)`: `q.push(1)` and `q.push(2)` are `true`, `q.push(3)` is `false`, then `q.pop()` is `Some(1)` and `q.len()` is `1`.
