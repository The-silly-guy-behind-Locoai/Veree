//! Types as written in the parsed AST: `TypeExpr` nodes, and units of
//! measure with their canonical text.

use crate::ast::{Name, TypeExprId};
use veree_diagnostics::Span;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct TypeExpr {
    pub kind: TypeExprKind,
    #[serde(skip)]
    pub span: Span,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum TypeExprKind {
    /// `i32`, `Str`, `Point`, `Option[i32]`, `Result[i32, Str]`.
    Named {
        name: Name,
        #[serde(default)]
        args: Vec<TypeExprId>,
    },
    /// `[T]`
    Array(TypeExprId),
    /// `&T` or `&mut T`: a borrowed parameter.
    Ref {
        #[serde(default)]
        mutable: bool,
        inner: TypeExprId,
    },
    /// `f64[m/s]`: a number with a unit of measure.
    Measure { base: Name, unit: UnitExpr },
    /// `2` in `Lock[2]`: a number as a type argument, a lock's level.
    Number(u64),
    /// `()`
    Unit,
    /// `fn(i64, Str) -> bool`, or `fn(Str)` for one that gives `()`: the
    /// type of function values.
    Fn {
        #[serde(default)]
        params: Vec<TypeExprId>,
        ret: Option<TypeExprId>,
    },
}

/// A unit of measure as written: each name with its power, negative
/// after `/`. `kg*m/s^2` is `[(kg, 1), (m, 1), (s, -2)]`; `1/s` is
/// `[(s, -1)]`.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct UnitExpr {
    #[serde(default)]
    pub factors: Vec<(Name, i32)>,
    #[serde(skip)]
    pub span: Span,
}

impl UnitExpr {
    /// The unit in its one written form: names in alphabetical order,
    /// powers summed, positive powers before `/`: `kg*m/s^2`, `1/s`.
    pub fn canonical(&self) -> String {
        let mut powers: std::collections::BTreeMap<&str, i32> = Default::default();
        for (n, p) in &self.factors {
            *powers.entry(n.text.as_str()).or_default() += p;
        }
        if powers.values().all(|p| *p == 0) {
            // It cancels out, which the checker reports: keep it as written.
            return unit_text(self.factors.iter().map(|(n, p)| (n.text.clone(), *p)));
        }
        unit_text(powers.into_iter().map(|(n, p)| (n.to_string(), p)))
    }
}

/// `kg*m/s^2` from names and powers, in the given order.
pub fn unit_text(powers: impl IntoIterator<Item = (String, i32)>) -> String {
    let part = |n: &str, p: i32| {
        if p == 1 {
            n.to_string()
        } else {
            format!("{n}^{p}")
        }
    };
    let (mut up, mut down) = (Vec::new(), Vec::new());
    for (n, p) in powers {
        if p > 0 {
            up.push(part(&n, p));
        } else if p < 0 {
            down.push(part(&n, -p));
        }
    }
    let top = if up.is_empty() {
        "1".to_string()
    } else {
        up.join("*")
    };
    if down.is_empty() {
        top
    } else {
        format!("{top}/{}", down.join("/"))
    }
}
