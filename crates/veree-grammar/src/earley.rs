//! An Earley recognizer for [`Grammar`]: does a text match the grammar,
//! and if not, how far does it get? It accepts any context-free grammar
//! (ambiguous, left-recursive, with empty rules), which is what lets the
//! grammar be written plainly. Used to test the grammar against real
//! files, and by `veree grammar --check`.

use crate::grammar::{E, Grammar};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Sym {
    Char {
        ranges: Vec<(char, char)>,
        negated: bool,
    },
    Rule(usize),
}

impl Sym {
    fn accepts(&self, c: char) -> bool {
        match self {
            Sym::Char { ranges, negated } => {
                ranges.iter().any(|(lo, hi)| *lo <= c && c <= *hi) != *negated
            }
            Sym::Rule(_) => false,
        }
    }
}

/// The grammar as plain productions over symbols.
pub struct Recognizer {
    /// Each production: the rule it defines and its symbols.
    prods: Vec<(usize, Vec<Sym>)>,
    /// The productions of each rule.
    by_rule: Vec<Vec<usize>>,
    nullable: Vec<bool>,
    start: usize,
}

impl Recognizer {
    pub fn new(g: &Grammar) -> Recognizer {
        let mut b = Builder {
            names: g.rules.iter().map(|(n, _)| n.clone()).collect(),
            prods: Vec::new(),
        };
        b.names.push("start".into());
        let count = g.rules.len();
        for (i, (_, e)) in g.rules.iter().enumerate() {
            let syms = b.syms(e);
            b.prods.push((i, syms));
        }
        b.prods.push((count, vec![Sym::Rule(0)]));
        let rules = b.names.len();
        let mut by_rule = vec![Vec::new(); rules];
        for (i, (lhs, _)) in b.prods.iter().enumerate() {
            by_rule[*lhs].push(i);
        }
        let mut nullable = vec![false; rules];
        loop {
            let mut changed = false;
            for (lhs, syms) in &b.prods {
                if !nullable[*lhs]
                    && syms
                        .iter()
                        .all(|s| matches!(s, Sym::Rule(r) if nullable[*r]))
                {
                    nullable[*lhs] = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        Recognizer {
            prods: b.prods,
            by_rule,
            nullable,
            start: count,
        }
    }

    /// `Ok` if `text` matches the grammar's first rule, or the byte offset
    /// of the first character it cannot get past.
    pub fn check(&self, text: &str) -> Result<(), usize> {
        let chars: Vec<(usize, char)> = text.char_indices().collect();
        let n = chars.len();
        // An item: production, dot, origin.
        type Item = (usize, usize, usize);
        let mut sets: Vec<Vec<Item>> = vec![Vec::new(); n + 1];
        let mut seen: Vec<HashSet<Item>> = vec![HashSet::new(); n + 1];
        let mut waiting: Vec<HashMap<usize, Vec<Item>>> = vec![HashMap::new(); n + 1];
        let add = |sets: &mut Vec<Vec<Item>>, seen: &mut Vec<HashSet<Item>>, k: usize, it: Item| {
            if seen[k].insert(it) {
                sets[k].push(it);
            }
        };
        for &p in &self.by_rule[self.start] {
            add(&mut sets, &mut seen, 0, (p, 0, 0));
        }
        let mut last = 0;
        for i in 0..=n {
            let mut j = 0;
            while j < sets[i].len() {
                let (p, dot, origin) = sets[i][j];
                j += 1;
                let (lhs, syms) = &self.prods[p];
                match syms.get(dot) {
                    Some(Sym::Rule(b)) => {
                        let b = *b;
                        waiting[i].entry(b).or_default().push((p, dot, origin));
                        for &q in &self.by_rule[b] {
                            add(&mut sets, &mut seen, i, (q, 0, i));
                        }
                        if self.nullable[b] {
                            add(&mut sets, &mut seen, i, (p, dot + 1, origin));
                        }
                    }
                    Some(s) => {
                        if i < n && s.accepts(chars[i].1) {
                            add(&mut sets, &mut seen, i + 1, (p, dot + 1, origin));
                        }
                    }
                    None => {
                        let parents = waiting[origin].get(lhs).cloned().unwrap_or_default();
                        for (q, d, o) in parents {
                            add(&mut sets, &mut seen, i, (q, d + 1, o));
                        }
                    }
                }
            }
            if !sets[i].is_empty() {
                last = i;
            }
        }
        let done = sets[n].iter().any(|&(p, dot, origin)| {
            origin == 0 && self.prods[p].0 == self.start && dot == self.prods[p].1.len()
        });
        if done {
            Ok(())
        } else {
            Err(chars.get(last).map_or(text.len(), |c| c.0))
        }
    }
}

struct Builder {
    names: Vec<String>,
    prods: Vec<(usize, Vec<Sym>)>,
}

impl Builder {
    fn fresh(&mut self) -> usize {
        self.names.push(format!("_{}", self.names.len()));
        self.names.len() - 1
    }

    fn syms(&mut self, e: &E) -> Vec<Sym> {
        match e {
            E::Lit(s) => s
                .chars()
                .map(|c| Sym::Char {
                    ranges: vec![(c, c)],
                    negated: false,
                })
                .collect(),
            E::Class { ranges, negated } => vec![Sym::Char {
                ranges: ranges.clone(),
                negated: *negated,
            }],
            E::Ref(name) => {
                let i = self
                    .names
                    .iter()
                    .position(|n| n == name)
                    .unwrap_or_else(|| panic!("no rule named {name}"));
                vec![Sym::Rule(i)]
            }
            E::Seq(items) => items.iter().flat_map(|i| self.syms(i)).collect(),
            E::Alt(items) => {
                let r = self.fresh();
                for i in items {
                    let s = self.syms(i);
                    self.prods.push((r, s));
                }
                vec![Sym::Rule(r)]
            }
            E::Star(i) | E::Plus(i) => {
                let r = self.fresh();
                let s = self.syms(i);
                let first = if matches!(e, E::Star(_)) {
                    Vec::new()
                } else {
                    s.clone()
                };
                self.prods.push((r, first));
                let mut more = vec![Sym::Rule(r)];
                more.extend(s);
                self.prods.push((r, more));
                vec![Sym::Rule(r)]
            }
            E::Opt(i) => {
                let r = self.fresh();
                let s = self.syms(i);
                self.prods.push((r, Vec::new()));
                self.prods.push((r, s));
                vec![Sym::Rule(r)]
            }
        }
    }
}
