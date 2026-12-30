//! How `print` and string interpolation show an f64. The C backend's
//! runtime implements the same rules, so both backends print the same text:
//!
//! - the shortest decimal digits that read back as the same value;
//! - plain notation when the decimal exponent is in -5..16, always with a
//!   fractional part (`1.0`, `0.001`, `123.25`);
//! - otherwise scientific notation with a fractional part (`1.0e20`,
//!   `2.5e-7`);
//! - `NaN`, `inf` and `-inf` for the special values; `-0.0` keeps its sign.

pub fn format_f64(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    // Rust's `{:e}` gives the shortest round-trip digits, like "-1.25e3".
    let sci = format!("{x:e}");
    let (mantissa, exp) = sci.split_once('e').expect("{:e} has an exponent");
    let exp: i32 = exp.parse().expect("exponent is an integer");
    let (negative, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => (true, m),
        None => (false, mantissa),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    layout(negative, &digits, exp)
}

/// Lay out a decimal number `0.d1d2d3... * 10^(exp+1)`, given its digits
/// (first digit nonzero unless the value is zero) and the exponent of the
/// first digit.
pub fn layout(negative: bool, digits: &str, exp: i32) -> String {
    let sign = if negative { "-" } else { "" };
    let n = digits.len() as i32;
    if (-5..16).contains(&exp) {
        if exp >= 0 {
            let int_len = exp + 1;
            let (int_part, frac) = if n > int_len {
                (
                    digits[..int_len as usize].to_string(),
                    digits[int_len as usize..].to_string(),
                )
            } else {
                let zeros = "0".repeat((int_len - n) as usize);
                (format!("{digits}{zeros}"), String::new())
            };
            let frac = if frac.is_empty() {
                "0".to_string()
            } else {
                frac
            };
            format!("{sign}{int_part}.{frac}")
        } else {
            let zeros = "0".repeat((-exp - 1) as usize);
            format!("{sign}0.{zeros}{digits}")
        }
    } else {
        let rest = if n > 1 { &digits[1..] } else { "0" };
        format!("{sign}{}.{rest}e{exp}", &digits[..1])
    }
}

#[cfg(test)]
mod tests {
    use super::format_f64;

    #[test]
    fn formats() {
        let cases = [
            (0.0, "0.0"),
            (-0.0, "-0.0"),
            (1.0, "1.0"),
            (1.5, "1.5"),
            (-2.25, "-2.25"),
            (100.0, "100.0"),
            (0.1, "0.1"),
            (0.001, "0.001"),
            (0.00001, "0.00001"),
            (0.000001, "1.0e-6"),
            (2.71, "2.71"),
            (1e15, "1000000000000000.0"),
            (1e16, "1.0e16"),
            (1.5e300, "1.5e300"),
            (0.1 + 0.2, "0.30000000000000004"),
            (f64::NAN, "NaN"),
            (f64::INFINITY, "inf"),
            (f64::NEG_INFINITY, "-inf"),
        ];
        for (x, want) in cases {
            assert_eq!(format_f64(x), want, "formatting {x:?}");
        }
    }
}
