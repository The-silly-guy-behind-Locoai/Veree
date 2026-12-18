//! `style` declarations. A style's values are constants, turned into CSS
//! here: sizes are whole pixels, colors `#rgb` or `#rrggbb`. A style that
//! sets a text color and a background (or one of them, against the page's
//! black on white) must meet the WCAG AA contrast ratio, 4.5 to 1.

use crate::Checker;
use veri_ast::tast::view::TStyle;
use veri_ast::{ExprKind, ItemKind, Name, StrPiece, StyleLine};
use veri_diagnostics::{Span, codes};

/// The least contrast between text and its background (WCAG AA).
const MIN_CONTRAST: f64 = 4.5;

/// The properties a style may set: Veri name, CSS name, kind of value.
const PROPS: &[(&str, &str, Kind)] = &[
    ("padding", "padding", Kind::Size),
    ("margin", "margin", Kind::Size),
    ("gap", "gap", Kind::Size),
    ("radius", "border-radius", Kind::Size),
    ("font_size", "font-size", Kind::Size),
    ("width", "width", Kind::Size),
    ("max_width", "max-width", Kind::Size),
    ("border", "border-width", Kind::Size),
    ("color", "color", Kind::Color),
    ("background", "background-color", Kind::Color),
    ("border_color", "border-color", Kind::Color),
    ("bold", "font-weight", Kind::Flag),
    ("italic", "font-style", Kind::Flag),
    ("align", "text-align", Kind::Align),
];

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Size,
    Color,
    Flag,
    Align,
}

impl Checker<'_> {
    /// Check every `style` of the main file into `TProgram.styles`.
    pub(crate) fn check_styles(&mut self) {
        let ast = self.ast;
        for item in &ast.items {
            if let ItemKind::Style { name, lines } = &item.kind {
                if self.prog.styles.iter().any(|s| s.name == name.text) {
                    self.error(
                        codes::DUPLICATE,
                        name.span,
                        format!("style `{}` is defined twice", name.text),
                    );
                }
                let style = self.style(name, lines, item.span);
                self.prog.styles.push(style);
            }
        }
    }

    fn style(&mut self, name: &Name, lines: &[StyleLine], span: Span) -> TStyle {
        let mut props: Vec<(String, String)> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        let (mut color, mut background) = (None, None);
        for line in lines {
            let StyleLine::Prop(p) = line else { continue };
            let Some(&(veri, css, kind)) = PROPS.iter().find(|(n, _, _)| *n == p.name.text) else {
                let known: Vec<&str> = PROPS.iter().map(|(n, _, _)| *n).collect();
                self.error_hint(
                    codes::BAD_STYLE,
                    p.name.span,
                    format!("`{}` is not a style property", p.name.text),
                    format!("a style sets {}", known.join(", ")),
                );
                continue;
            };
            if seen.contains(&veri) {
                self.error(
                    codes::DUPLICATE,
                    p.name.span,
                    format!("`{veri}` is set twice in this style"),
                );
                continue;
            }
            seen.push(veri);
            let Some(value) = self.style_value(veri, kind, p.value) else {
                continue;
            };
            if veri == "color" {
                color = rgb(&value);
            } else if veri == "background" {
                background = rgb(&value);
            }
            if veri == "border" {
                props.push(("border-style".into(), "solid".into()));
            }
            props.push((css.to_string(), value));
        }
        if color.is_some() || background.is_some() {
            let fg = color.unwrap_or((0, 0, 0));
            let bg = background.unwrap_or((255, 255, 255));
            let ratio = contrast(fg, bg);
            if ratio < MIN_CONTRAST {
                self.error_hint(
                    codes::LOW_CONTRAST,
                    span,
                    format!(
                        "style `{}` has text that is hard to read: contrast {:.2} to 1",
                        name.text,
                        (ratio * 100.0).floor() / 100.0
                    ),
                    format!(
                        "text and its background need a contrast of at least {MIN_CONTRAST} to 1; make one darker or the other lighter{}",
                        if color.is_none() || background.is_none() {
                            " (the page's text is black on white)"
                        } else {
                            ""
                        }
                    ),
                );
            }
        }
        TStyle {
            name: name.text.clone(),
            props,
        }
    }

    /// The CSS text of one property's value, or None after an error.
    fn style_value(&mut self, prop: &str, kind: Kind, value: veri_ast::ExprId) -> Option<String> {
        let e = self.ast.expr(value);
        let text = match &e.kind {
            ExprKind::Str(pieces) => match pieces.as_slice() {
                [] => Some(String::new()),
                [StrPiece::Text(t)] => Some(t.clone()),
                _ => None,
            },
            _ => None,
        };
        let (ok, want) = match kind {
            Kind::Size => match e.kind {
                ExprKind::Int(n) if n <= 10_000 => return Some(format!("{n}px")),
                _ => (false, "a whole number of pixels, such as `16`"),
            },
            Kind::Flag => match e.kind {
                ExprKind::Bool(b) => {
                    let on = if prop == "bold" { "bold" } else { "italic" };
                    return Some(if b { on.into() } else { "normal".into() });
                }
                _ => (false, "`true` or `false`"),
            },
            Kind::Color => (
                text.as_deref().is_some_and(|t| rgb(t).is_some()),
                "a color written `\"#rrggbb\"` or `\"#rgb\"`",
            ),
            Kind::Align => (
                matches!(text.as_deref(), Some("left" | "center" | "right")),
                "`\"left\"`, `\"center\"` or `\"right\"`",
            ),
        };
        if ok {
            return text;
        }
        self.error_hint(
            codes::BAD_STYLE,
            e.span,
            format!("`{prop}` needs {want}"),
            "a style's values are written out, not computed",
        );
        None
    }
}

/// `#rgb` or `#rrggbb` as red, green and blue.
fn rgb(text: &str) -> Option<(u8, u8, u8)> {
    let hex = text.strip_prefix('#')?;
    if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |i: usize, n: usize| u8::from_str_radix(&hex[i..i + n], 16).ok();
    match hex.len() {
        3 => Some((digit(0, 1)? * 17, digit(1, 1)? * 17, digit(2, 1)? * 17)),
        6 => Some((digit(0, 2)?, digit(2, 2)?, digit(4, 2)?)),
        _ => None,
    }
}

/// The WCAG contrast ratio of two colors, from 1 to 21.
fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f64 {
    let (la, lb) = (luminance(a), luminance(b));
    let (hi, lo) = if la > lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Relative luminance, as WCAG 2 defines it.
fn luminance((r, g, b): (u8, u8, u8)) -> f64 {
    let channel = |c: u8| {
        let c = c as f64 / 255.0;
        if c <= 0.03928 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn contrast_of_black_on_white_is_21() {
        assert!((contrast((0, 0, 0), (255, 255, 255)) - 21.0).abs() < 1e-9);
        assert_eq!(rgb("#fff"), Some((255, 255, 255)));
        assert_eq!(rgb("#12"), None);
        assert!(contrast((0x77, 0x77, 0x77), (255, 255, 255)) < MIN_CONTRAST);
        assert!(contrast((0x76, 0x76, 0x76), (255, 255, 255)) >= MIN_CONTRAST);
    }
}
