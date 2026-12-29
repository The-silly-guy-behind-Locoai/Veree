# Body mass index class

```
fn bmi_class(weight_kg: f64, height_m: f64) -> Str
```

The body mass index is `weight_kg / (height_m * height_m)`. Return `"underweight"` when it is below 18.5, `"normal"` when it is at least 18.5 and below 25.0, `"overweight"` when it is at least 25.0 and below 30.0, and `"obese"` from 30.0 up. The height is above 0.

Examples: `bmi_class(50.0, 1.8)` is `"underweight"` (15.4), `bmi_class(70.0, 1.75)` is `"normal"` (22.9), `bmi_class(100.0, 1.8)` is `"obese"` (30.9).
