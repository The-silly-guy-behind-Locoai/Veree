# A trait for shapes

```
trait Shape:
    fn area(self) -> i64
    fn name(self) -> Str

type Square:
    side: i64

type Rect:
    width: i64
    height: i64

fn describe[T: Shape](x: T) -> Str
fn total_area[T: Shape](xs: &[T]) -> i64
fn largest[T: Shape](xs: &[T]) -> Option[i64]
```

Define the trait, the two structs and the three generic functions exactly as written, and write `impl Shape for Square:` and `impl Shape for Rect:` blocks.

- `Square.area` is `side * side` and its `name` is `"square"`; `Rect.area` is `width * height` and its `name` is `"rect"`.
- `describe(x)` is `"NAME with area AREA"`, for example `"rect with area 6"`.
- `total_area(xs)` is the sum of the areas (0 for an empty array).
- `largest(xs)` is the position (`Some(i)`) of the shape with the largest area, the first one when several tie, and `None` when `xs` is empty.

A function with a bound `[T: Shape]` may call `x.area()` and `x.name()` on its `T` values. Areas never overflow in the tests.

Example: `describe(Square(side: 3))` is `"square with area 9"`; `total_area(&[Rect(width: 2, height: 3), Rect(width: 1, height: 1)])` is `7`.
