# A small stack machine

```
type Op = Push(value: i64) or Add or Mul or Neg or Dup

fn run(ops: &[Op]) -> Result[i64, Str]
```

Define `Op` exactly as written. `run` executes the operations in order on a stack of numbers, which starts empty, and returns the number on top when the program ends.

- `Push(value)` puts `value` on the stack.
- `Add` and `Mul` take the top two numbers and put back their sum or product.
- `Neg` replaces the top number by its negation.
- `Dup` pushes a copy of the top number.

When an operation needs more numbers than the stack holds, or the program ends with an empty stack, the result is `Err("stack empty")`. Arithmetic never overflows in the tests.

Examples: `run(&[Push(value: 2), Push(value: 3), Add])` is `Ok(5)`; `run(&[Push(value: 4), Dup, Mul, Neg])` is `Ok(-16)`; `run(&[Push(value: 1), Add])` is `Err("stack empty")`; `run(&[])` is `Err("stack empty")`.
