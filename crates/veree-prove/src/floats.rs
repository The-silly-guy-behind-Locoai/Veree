//! A first try at questions about floats. Z3 decides `Float64` bit by
//! bit, which takes seconds for one multiplication and never ends for
//! some divisions. Most contracts on floats only need what is true of all
//! rounding (floats.smt2), so a question is first asked in those terms.
//! They leave things out, so only `unsat` counts; for anything else, the
//! exact question follows, and with it the counterexample.

/// What the solver is told of floats.
pub const FACTS: &str = include_str!("floats.smt2");

/// The work Z3 may do on the first try: a fifteenth of a whole question.
const RLIMIT: u64 = 1_000_000;

/// Each operation in exact terms, and in those of floats.smt2. One that
/// is missing stays as it is, and Z3's answer is an error, not `unsat`.
const NAMES: [(&str, &str); 13] = [
    ("(fp.leq ", "(f!leq "),
    ("(fp.lt ", "(f!lt "),
    ("(fp.geq ", "(f!geq "),
    ("(fp.gt ", "(f!gt "),
    ("(fp.eq ", "(f!eq "),
    ("(fp.neg ", "(f!neg "),
    ("(fp.abs ", "(f!abs "),
    ("(fp.add RNE ", "(f!add "),
    ("(fp.sub RNE ", "(f!sub "),
    ("(fp.mul RNE ", "(f!mul "),
    ("(fp.div RNE ", "(f!div "),
    ("((_ to_fp 11 53) RNE ", "(f!rnd "),
    ("Float64", "f!64"),
];

/// The commands that ask whether `formula` can hold together with
/// `facts`; `None` if it has nothing to do with floats.
pub fn script(facts: &[String], formula: &str) -> Option<String> {
    let about = |f: &String| f.starts_with("(define-fun ") && f.contains("(fp");
    if !formula.contains("(fp") && !facts.iter().any(about) {
        return None;
    }
    let mut said = String::new();
    for f in facts {
        said.push_str(f);
        said.push('\n');
    }
    said.push_str(&format!("(assert {formula})\n"));
    for (exact, short) in NAMES {
        said = said.replace(exact, short);
    }
    let mut literals = Vec::new();
    let said = named(&said, &mut literals);
    let mut out = format!("(set-option :smt.mbqi false)\n(set-option :rlimit {RLIMIT})\n");
    for line in FACTS.lines().filter(|l| !l.starts_with(';')) {
        out.push_str(line);
        out.push('\n');
    }
    for bits in literals {
        let (name, value) = (name(&bits), value(&bits)?);
        out.push_str(&format!(
            "(declare-const {name} f!64)\n(assert (and (f!fin {name}) (= (f!val {name}) {value})))\n"
        ));
    }
    out.push_str(&said);
    out.push_str("(check-sat)");
    Some(out)
}

/// A literal's sign, exponent and mantissa.
type Bits = (u64, u64, u64);

fn name((sign, exp, mant): &Bits) -> String {
    format!("f!{sign}_{exp}_{mant}")
}

/// `text` with each literal `(fp #b0 #b... #b...)` as a constant.
fn named(text: &str, literals: &mut Vec<Bits>) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find("(fp #b") {
        out.push_str(&rest[..at]);
        let end = at + rest[at..].find(')').unwrap_or(0) + 1;
        let mut parts = rest[at..end - 1]
            .split(" #b")
            .skip(1)
            .map(|b| u64::from_str_radix(b, 2).unwrap_or(0));
        let mut next = || parts.next().unwrap_or(0);
        let bits = (next(), next(), next());
        out.push_str(&name(&bits));
        if !literals.contains(&bits) {
            literals.push(bits);
        }
        rest = &rest[end..];
    }
    out.push_str(rest);
    out
}

/// The exact value, as a product of integers and powers of two; `None`
/// for an infinity or NaN, which no literal is.
fn value((sign, exp, mant): &Bits) -> Option<String> {
    if *exp == 2047 {
        return None;
    }
    let (whole, power) = if *exp == 0 {
        (*mant, -1074)
    } else {
        (mant + (1 << 52), *exp as i64 - 1075)
    };
    let scale = format!(
        "(* {}.0{})",
        1u64 << (power.abs() % 60),
        " f!p60".repeat((power.abs() / 60) as usize)
    );
    let op = if power < 0 { "/" } else { "*" };
    let size = format!("({op} {whole}.0 {scale})");
    Some(if *sign == 1 {
        format!("(- {size})")
    } else {
        size
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_are_exact() {
        let bits = |x: f64| {
            let b = x.to_bits();
            (b >> 63, (b >> 52) & 0x7ff, b & ((1 << 52) - 1))
        };
        assert_eq!(
            value(&bits(1.0)).unwrap(),
            "(/ 4503599627370496.0 (* 4503599627370496.0))"
        );
        assert_eq!(
            value(&bits(-2f64.powi(52))).unwrap(),
            "(- (* 4503599627370496.0 (* 1.0)))"
        );
        assert_eq!(
            value(&bits(5e-324)).unwrap().matches("f!p60").count(),
            1074 / 60
        );
        assert_eq!(value(&bits(f64::NAN)), None);
    }

    #[test]
    fn only_floats_are_translated() {
        assert_eq!(script(&[], "(< 1 2)"), None);
        let s = script(
            &["(declare-const x_1 Float64)".into()],
            "(fp.lt x_1 (fp.add RNE x_1 x_1))",
        );
        let s = s.unwrap();
        assert!(s.ends_with(
            "(declare-const x_1 f!64)\n(assert (f!lt x_1 (f!add x_1 x_1)))\n(check-sat)"
        ));
    }
}
