//! `style` declarations. A style's values are constants, turned into CSS
//! here: sizes are whole pixels, colors `#rgb` or `#rrggbb`. A style that
//! sets a text color and a background (or one of them, against the page's
//! black on white) must meet the WCAG AA contrast ratio, 4.5 to 1.

use crate::Checker;
use veree_ast::tast::view::TStyle;
use veree_ast::{ExprId, ExprKind, ItemKind, Name, StrPiece, StyleLine};
use veree_diagnostics::{Span, codes};

/// The least contrast between text and its background (WCAG AA).
const MIN_CONTRAST: f64 = 4.5;

/// The properties a style may set: Veree name, CSS name, kind of value.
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
    /// Check every `style` of every file into `TProgram.styles`, each
    /// by its qualified name (`ui.parts.card`); `pub` ones are also in
    /// `ui_public`. The theme is the main file's.
    pub(crate) fn check_styles(&mut self) {
        let prev = self.enter(0);
        let theme = self.theme();
        for m in 0..self.modules.len() {
            self.enter(m);
            let ast = self.ast;
            for item in &ast.items {
                match &item.kind {
                    ItemKind::Style { name, lines } => {
                        let key = self.key(&name.text);
                        if self.prog.styles.iter().any(|s| s.name == key) {
                            self.error(
                                codes::DUPLICATE,
                                name.span,
                                format!("style `{}` is defined twice", name.text),
                            );
                        }
                        let mut style = self.style(name, lines, item.span, &theme);
                        style.name = key.clone();
                        if item.public {
                            self.ui_public.insert(key);
                        }
                        self.prog.styles.push(style);
                    }
                    ItemKind::Theme { .. } if m != 0 => self.error_hint(
                        codes::BAD_STYLE,
                        item.span,
                        "a module has no `theme:`",
                        "the theme belongs to the program: put it in the main file, and use `theme.name` in any module's styles",
                    ),
                    _ => {}
                }
            }
        }
        self.enter(prev);
    }

    /// The names of the file's `theme:` and their values.
    fn theme(&mut self) -> Vec<(String, ExprId)> {
        let ast = self.ast;
        let mut theme: Vec<(String, ExprId)> = Vec::new();
        let mut seen_theme = false;
        for item in &ast.items {
            let ItemKind::Theme { lines } = &item.kind else {
                continue;
            };
            if seen_theme {
                self.error_hint(
                    codes::DUPLICATE,
                    item.span,
                    "a program has one `theme:`",
                    "put every value in the first `theme:`",
                );
            }
            seen_theme = true;
            for line in lines {
                let StyleLine::Prop(p) = line else { continue };
                if theme.iter().any(|(n, _)| *n == p.name.text) {
                    self.error(
                        codes::DUPLICATE,
                        p.name.span,
                        format!("`theme.{}` is set twice", p.name.text),
                    );
                    continue;
                }
                theme.push((p.name.text.clone(), p.value));
            }
        }
        theme
    }

    fn style(
        &mut self,
        name: &Name,
        lines: &[StyleLine],
        span: Span,
        theme: &[(String, ExprId)],
    ) -> TStyle {
        let mut props: Vec<(String, String)> = Vec::new();
        let mut seen: Vec<&str> = Vec::new();
        let (mut color, mut background) = (None, None);
        for line in lines {
            let StyleLine::Prop(p) = line else { continue };
            let Some(&(veree, css, kind)) = PROPS.iter().find(|(n, _, _)| *n == p.name.text) else {
                let known: Vec<&str> = PROPS.iter().map(|(n, _, _)| *n).collect();
                self.error_hint(
                    codes::BAD_STYLE,
                    p.name.span,
                    format!("`{}` is not a style property", p.name.text),
                    format!("a style sets {}", known.join(", ")),
                );
                continue;
            };
            if seen.contains(&veree) {
                self.error(
                    codes::DUPLICATE,
                    p.name.span,
                    format!("`{veree}` is set twice in this style"),
                );
                continue;
            }
            seen.push(veree);
            let Some(value) = self.style_value(veree, kind, p.value, theme) else {
                continue;
            };
            if veree == "color" {
                color = rgb(&value);
            } else if veree == "background" {
                background = rgb(&value);
            }
            if veree == "border" {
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
    fn style_value(
        &mut self,
        prop: &str,
        kind: Kind,
        value: ExprId,
        theme: &[(String, ExprId)],
    ) -> Option<String> {
        // `theme.text`: the value the theme gives that name.
        let (mut value, used_at) = (value, self.ast.expr(value).span);
        let mut from_theme = None;
        if let ExprKind::Field(base, field) = &self.ast.expr(value).kind
            && matches!(&self.ast.expr(*base).kind, ExprKind::Name(n) if n == "theme")
        {
            match theme.iter().find(|(n, _)| *n == field.text) {
                Some((_, v)) => {
                    value = *v;
                    from_theme = Some(field.text.clone());
                }
                None => {
                    let names: Vec<String> = theme.iter().map(|(n, _)| format!("`{n}`")).collect();
                    let hint = if names.is_empty() {
                        "declare values in a `theme:` block, such as `text: \"#1a1a1a\"`"
                            .to_string()
                    } else {
                        format!("the theme has {}", names.join(", "))
                    };
                    let msg = format!("the theme has no `{}`", field.text);
                    self.error_hint(codes::BAD_STYLE, field.span, msg, hint);
                    return None;
                }
            }
        }
        // A theme's values are in the main file.
        let prev = if from_theme.is_some() {
            self.enter(0)
        } else {
            self.module
        };
        let css = self.literal_value(prop, kind, value, from_theme, used_at);
        self.enter(prev);
        css
    }

    /// The CSS text of a value written out, maybe taken from the theme.
    fn literal_value(
        &mut self,
        prop: &str,
        kind: Kind,
        value: ExprId,
        from_theme: Option<String>,
        used_at: Span,
    ) -> Option<String> {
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
        match from_theme {
            Some(name) => self.error_hint(
                codes::BAD_STYLE,
                used_at,
                format!("`{prop}` needs {want}, and `theme.{name}` is not one"),
                "use a theme value of the right kind, or write the value here",
            ),
            None => self.error_hint(
                codes::BAD_STYLE,
                e.span,
                format!("`{prop}` needs {want}"),
                "a style's values are written out, not computed",
            ),
        }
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
