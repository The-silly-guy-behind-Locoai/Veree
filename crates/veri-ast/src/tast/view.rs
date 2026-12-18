//! Checked `style` and `view` declarations. Every expression of a view is
//! a function of the names in scope there: the view's parameters, then
//! its states, then the variables of enclosing `for` nodes, in that
//! order. A click handler takes the states as `&mut`.

use super::FnId;

/// A style, with each property's value as CSS.
#[derive(Clone, Debug)]
pub struct TStyle {
    pub name: String,
    /// CSS property and value, such as `("padding", "16px")`.
    pub props: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub struct TView {
    pub name: String,
    pub params: Vec<String>,
    /// Each state's name and the function from the parameters that gives
    /// its first value.
    pub states: Vec<(String, FnId)>,
    pub body: Vec<TNode>,
}

#[derive(Clone, Debug)]
pub enum TNode {
    Text {
        value: FnId,
        style: Option<usize>,
    },
    Button {
        label: FnId,
        style: Option<usize>,
        on_click: FnId,
    },
    Image {
        src: FnId,
        alt: FnId,
    },
    /// A labelled text field for the state with this index.
    Input {
        label: FnId,
        state: usize,
    },
    /// A link to the view with this index, which has no parameters.
    Link {
        label: FnId,
        to: usize,
        style: Option<usize>,
    },
    Stack {
        row: bool,
        gap: Option<i64>,
        style: Option<usize>,
        children: Vec<TNode>,
    },
    If {
        branches: Vec<(FnId, Vec<TNode>)>,
        otherwise: Vec<TNode>,
    },
    /// Nodes for each element of an array, or each number from `items`
    /// up to `hi`; inside, the element is the last name in scope.
    For {
        items: FnId,
        hi: Option<FnId>,
        body: Vec<TNode>,
    },
    /// Another view, with a function for each of its parameters.
    Use {
        view: usize,
        args: Vec<FnId>,
    },
}
