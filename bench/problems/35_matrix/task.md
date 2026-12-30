# Matrices

```
type Matrix:
    rows: i64
    cols: i64
    data: [i64]

impl Matrix:
    fn zeros(rows: i64, cols: i64) -> Matrix
    fn get(self, r: i64, c: i64) -> i64
    fn set(self, r: i64, c: i64, v: i64) -> Matrix
    fn transpose(self) -> Matrix

fn multiply(a: Matrix, b: Matrix) -> Result[Matrix, Str]
```

Define the type and these functions exactly. A matrix stores its numbers row by row in `data`: the element at row `r`, column `c` is `data[r * cols + c]`, and `data.len` is always `rows * cols`. Sizes are small (below 20) and never negative.

- `Matrix.zeros(rows, cols)` is a matrix of zeros.
- `get(r, c)` reads one element (`r` and `c` are in range).
- `set(r, c, v)` returns a **new** matrix with that element replaced; the original is unchanged.
- `transpose()` swaps rows and columns.
- `multiply(a, b)` is the usual matrix product (a `rows x k` matrix times a `k x cols` matrix). When `a.cols != b.rows` it is `Err("size mismatch: AxB times CxD")`, with `A`, `B` the rows and columns of `a` and `C`, `D` those of `b`. Products never overflow in the tests.

Example: `Matrix.zeros(1, 2)` is `Matrix(rows: 1, cols: 2, data: [0, 0])`. The product of `[[1, 2, 3], [4, 5, 6]]` and `[[7, 8], [9, 10], [11, 12]]` is `[[58, 64], [139, 154]]`.
