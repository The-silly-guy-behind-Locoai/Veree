//! `style` and `view` declarations: the UI layer, compiled to HTML, CSS
//! and JavaScript by `veree build --target web`.

use crate::ast::{BlockId, Comment, ExprId, Name, Param};
use veree_diagnostics::Span;

/// `padding: 16` in a `style` block.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct StyleProp {
    pub name: Name,
    pub value: ExprId,
}

/// A line of a `style` block.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum StyleLine {
    Prop(StyleProp),
    Comment(Comment),
}

/// `view Name(params):` with its `requires`, `state` and `invariant`
/// lines and the nodes it shows.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ViewDecl {
    pub name: Name,
    #[serde(default)]
    pub params: Vec<Param>,
    /// What must hold of the parameters.
    #[serde(default)]
    pub requires: Vec<ExprId>,
    #[serde(default)]
    pub states: Vec<ViewState>,
    /// What holds of the states from the start and after every change.
    #[serde(default)]
    pub invariants: Vec<ExprId>,
    #[serde(default)]
    pub body: Vec<ViewNode>,
}

/// `state count = start`: a value the view keeps and its event handlers
/// change.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ViewState {
    pub name: Name,
    pub value: ExprId,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ViewNode {
    pub kind: ViewNodeKind,
    #[serde(skip)]
    pub span: Span,
    #[serde(default)]
    pub blank_before: bool,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum ViewNodeKind {
    /// `text e`, optionally `style: s`.
    Text {
        value: ExprId,
        style: Option<Name>,
    },
    /// `button e on click: handler`.
    Button {
        label: ExprId,
        style: Option<Name>,
        on_click: BlockId,
    },
    /// `image src alt: text`.
    Image {
        src: ExprId,
        alt: ExprId,
    },
    /// `input "Label" bind: name`: a text field with a label, showing and
    /// changing the `Str` state `name`.
    Input {
        label: ExprId,
        bind: Name,
    },
    /// `link e to: View`: shows the view named, which has no parameters.
    Link {
        label: ExprId,
        to: Name,
        style: Option<Name>,
    },
    /// `column(gap: 8, style: s):` or `row(...)` with its children.
    Stack {
        #[serde(default)]
        row: bool,
        gap: Option<ExprId>,
        style: Option<Name>,
        #[serde(default)]
        children: Vec<ViewNode>,
    },
    /// `if` / `elif` / `else` with nodes in each branch.
    If {
        #[serde(default)]
        branches: Vec<(ExprId, Vec<ViewNode>)>,
        otherwise: Option<Vec<ViewNode>>,
    },
    /// `for x in xs:` with nodes for each element, or `for i in lo..hi:`
    /// (then `items` is `lo`).
    For {
        var: Name,
        items: ExprId,
        hi: Option<ExprId>,
        #[serde(default)]
        body: Vec<ViewNode>,
    },
    /// Another view: `Counter(start: 5)`, a call with named arguments.
    Use(ExprId),
    Comment(Comment),
}
