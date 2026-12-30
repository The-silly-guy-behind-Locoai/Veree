# Shapes

Your answer must define this sum type exactly as written, and the three functions.

```
type Shape = Circle(radius: f64) or Rect(width: f64, height: f64) or Triangle(base: f64, height: f64)

fn area(s: Shape) -> f64
fn name(s: Shape) -> Str
fn scale(s: Shape, k: f64) -> Shape
```

- `area` is `3.14159 * radius * radius` for a circle (use exactly that constant), `width * height` for a rectangle and `base * height / 2.0` for a triangle.
- `name` is `"circle"`, `"rect"` or `"triangle"`.
- `scale` multiplies every length of the shape by `k` (so its area becomes `k * k` times larger). `k` is positive.

Examples: `area(Rect(width: 2.0, height: 3.0))` is `6.0`; `name(Triangle(base: 1.0, height: 1.0))` is `"triangle"`; `scale(Circle(radius: 2.0), 0.5)` is `Circle(radius: 1.0)`.
