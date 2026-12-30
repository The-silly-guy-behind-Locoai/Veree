//! `Syntax` values: the parser's tree as `veree ast` prints it, one node
//! per line. A line's first word is the node's `kind`, the rest its
//! `text`, and the lines indented under it its `kids`. Code macros take
//! and give them; `quote:` blocks make them.

use crate::ast::{Ast, BlockId, StmtKind};
use crate::dump::{dump_block, dump_expr};

/// The name of the built-in struct of trees.
pub const SYNTAX_TYPE: &str = "Syntax";
/// Its fields, in order: `kind: Str`, `text: Str`, `kids: [Syntax]`.
pub const SYNTAX_FIELDS: [&str; 3] = ["kind", "text", "kids"];

/// One node of a tree.
#[derive(Clone, Debug, PartialEq)]
pub struct Tree {
    pub kind: String,
    pub text: String,
    pub kids: Vec<Tree>,
}

impl Tree {
    /// The tree of a dump: its first line and what is indented under it.
    pub fn from_dump(dump: &str) -> Tree {
        let lines: Vec<(usize, &str)> = dump
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| ((l.len() - l.trim_start().len()) / 2, l.trim_start()))
            .collect();
        let mut at = 0;
        read(&lines, &mut at)
    }

    /// The tree's lines as `veree ast` prints them.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        self.dump_into(0, &mut out);
        out
    }

    fn dump_into(&self, depth: usize, out: &mut String) {
        out.push_str(&"  ".repeat(depth));
        out.push_str(&self.kind);
        if !self.text.is_empty() {
            out.push(' ');
            out.push_str(&self.text);
        }
        out.push('\n');
        for k in &self.kids {
            k.dump_into(depth + 1, out);
        }
    }

    /// The tree of a block of code: its one expression's, or the
    /// block's when it has statements.
    pub fn of_block(ast: &Ast, body: BlockId) -> Tree {
        let mut real = ast
            .block(body)
            .stmts
            .iter()
            .filter(|s| !matches!(s.kind, StmtKind::Comment(_)));
        match (real.next().map(|s| &s.kind), real.next()) {
            (Some(StmtKind::Expr(e)), None) => Tree::from_dump(&dump_expr(ast, *e)),
            _ => Tree::from_dump(&dump_block(ast, body)),
        }
    }
}

fn read(lines: &[(usize, &str)], at: &mut usize) -> Tree {
    let (depth, line) = lines[*at];
    *at += 1;
    let (kind, text) = line.split_once(' ').unwrap_or((line, ""));
    let mut kids = Vec::new();
    while *at < lines.len() && lines[*at].0 > depth {
        kids.push(read(lines, at));
    }
    Tree {
        kind: kind.to_string(),
        text: text.to_string(),
        kids,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_and_prints_a_dump() {
        let dump = "Binary +\n  Name x\n  Call f\n    Int 1\n";
        let t = Tree::from_dump(dump);
        assert_eq!(t.kind, "Binary");
        assert_eq!(t.text, "+");
        assert_eq!(t.kids[1].kids[0].text, "1");
        assert_eq!(t.dump(), dump);
    }
}
