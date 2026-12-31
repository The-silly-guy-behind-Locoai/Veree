//! `veree explain`: every contract of a program as a plain English
//! sentence. The sentences come from fixed templates over the typed AST,
//! so they say exactly what the contract says; people spot a wrong
//! sentence more easily than a wrong formula.

use veree_ast::tast::*;
use veree_ast::walk::children;
use veree_diagnostics::{Sources, one_line};

/// The explanation of every function that has a contract.
pub fn explain(prog: &TProgram, sources: &Sources) -> String {
    let mut out = String::new();
    // Refinement types first: the fact each one adds to its base type.
    for t in &prog.types {
        if let TypeDef::Distinct {
            name,
            base,
            refine: Some(r),
        } = t
        {
            let f = prog.func(r.pred);
            let x = Explainer { prog, sources, f };
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!(
                "type {name}\n  Is: any {} where {}.\n",
                prog.ty_name(base),
                x.sentence(f.body)
            ));
        }
    }
    // Trait laws, once per trait (every `impl` has the same law).
    let mut said: Vec<(String, String)> = Vec::new();
    for law in &prog.laws {
        let key = (law.trait_name.clone(), law.name.clone());
        if said.contains(&key) {
            continue;
        }
        said.push(key);
        let f = prog.func(law.func);
        let x = Explainer { prog, sources, f };
        let params: Vec<&str> = f
            .params
            .iter()
            .map(|p| f.locals[p.0 as usize].name.as_str())
            .collect();
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!(
            "law {} of {}\n  For every {}: {}.\n",
            law.name,
            law.trait_name,
            join(
                &params.iter().map(|p| p.to_string()).collect::<Vec<_>>(),
                "and"
            ),
            x.sentence(f.body)
        ));
    }
    for v in &prog.views {
        let mut lines = Vec::new();
        for (word, rules) in [("Needs", &v.requires), ("Keeps", &v.invariants)] {
            for r in rules {
                let f = prog.func(r.func);
                let x = Explainer { prog, sources, f };
                lines.push(format!("  {word}: {}.\n", x.sentence(f.body)));
            }
        }
        if !lines.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!("view {}({})\n", v.name, v.params.join(", ")));
            out.push_str(&lines.concat());
        }
    }
    // Laws are explained above; examples and tests are not functions of
    // the program.
    let laws: Vec<usize> = prog.not_compiled();
    let mut seen: Vec<String> = Vec::new();
    for (i, f) in prog.fns.iter().enumerate() {
        if laws.contains(&i) {
            continue;
        }
        // Copies of a generic function share its source: explain it once,
        // under the template's name.
        let name = template_name(&f.name);
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let x = Explainer { prog, sources, f };
        let lines = x.lines();
        if lines.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&x.header());
        out.push('\n');
        for line in lines {
            out.push_str("  ");
            out.push_str(&line);
            out.push('\n');
        }
    }
    if out.is_empty() {
        out.push_str("no contracts to explain\n");
    }
    out
}

struct Explainer<'a> {
    prog: &'a TProgram,
    sources: &'a Sources,
    f: &'a TFn,
}

impl Explainer<'_> {
    fn header(&self) -> String {
        let params: Vec<&str> = self
            .f
            .params
            .iter()
            .map(|p| self.f.locals[p.0 as usize].name.as_str())
            .collect();
        format!("{}({})", template_name(&self.f.name), params.join(", "))
    }

    fn lines(&self) -> Vec<String> {
        let mut out = Vec::new();
        let external = self
            .prog
            .externs
            .iter()
            .find(|(id, _)| std::ptr::eq(self.prog.func(**id), self.f));
        if let Some((_, e)) = external {
            out.push(format!(
                "Calls C: `{}` in library `{}`, which nothing here proves.",
                e.symbol, e.library
            ));
        }
        for c in &self.f.requires {
            out.push(format!("Needs: {}.", self.sentence(c.cond)));
        }
        for c in &self.f.ensures {
            // A `trusted` line of an extern function.
            let says = if c.trusted {
                "Trusted to promise"
            } else {
                "Promises"
            };
            out.push(format!("{says}: {}.", self.sentence(c.cond)));
        }
        if self.f.no_alloc.is_some() {
            out.push(
                "Promises: it allocates no memory, and neither does anything it calls.".into(),
            );
        }
        if let Some((n, _)) = self.f.stack {
            out.push(format!(
                "Promises: in native code, a call takes at most {n} bytes of the stack."
            ));
        }
        if let Some(d) = &self.f.decreases {
            out.push(format!(
                "Ends: {} goes down at every call it makes of itself, and never below 0.",
                self.term(d.cond)
            ));
        }
        let name = template_name(&self.f.name);
        for e in self.prog.examples.iter().filter(|e| e.function == name) {
            out.push(format!("For example: `{}`.", e.text));
        }
        self.body_lines(self.f.body, &mut out);
        // What a call may change, said only alongside a contract.
        let changed: Vec<String> = self
            .f
            .params
            .iter()
            .zip(&self.f.modes)
            .filter(|(_, m)| **m == ParamMode::Mut)
            .map(|(p, _)| self.f.locals[p.0 as usize].name.clone())
            .collect();
        if !out.is_empty() && !changed.is_empty() {
            out.insert(0, format!("Changes: {}.", join(&changed, "and")));
        }
        out
    }

    /// Loop contracts and assertions, in source order.
    fn body_lines(&self, id: TExprId, out: &mut Vec<String>) {
        let e = self.prog.expr(id);
        match &e.kind {
            TExprKind::Loop {
                invariants,
                decreases,
                ..
            } => {
                let at = self.sources.location(e.span.start);
                for c in invariants {
                    out.push(format!(
                        "The loop at {at} keeps this true each time its body starts: {}.",
                        self.sentence(c.cond)
                    ));
                }
                if let Some(d) = decreases {
                    out.push(format!(
                        "The loop at {at} ends: {} goes down each time and never below 0.",
                        self.term(d.cond)
                    ));
                }
            }
            // Said once, with the function's contracts.
            TExprKind::Assert(c) if c.recursion.is_some() => {}
            TExprKind::Assert(c) if c.trusted => {
                let at = self.sources.location(c.span.start);
                out.push(format!(
                    "At {at}, trusts without proof that {} (checked when it runs).",
                    self.sentence(c.cond)
                ));
            }
            TExprKind::Assert(c) => {
                let at = self.sources.location(c.span.start);
                out.push(format!("At {at}, asserts that {}.", self.sentence(c.cond)));
            }
            _ => {}
        }
        for c in children(self.prog, id) {
            self.body_lines(c, out);
        }
    }

    /// A condition as a clause of a sentence.
    fn sentence(&self, id: TExprId) -> String {
        match &self.prog.expr(id).kind {
            TExprKind::Block(items) if items.len() == 1 => self.sentence(items[0]),
            TExprKind::Bool(b) => b.to_string(),
            TExprKind::Compare(op, a, b) => {
                format!("{} {} {}", self.term(*a), verb(*op), self.term(*b))
            }
            TExprKind::Chain(items, ops) => self.chain(items, ops),
            TExprKind::And(..) => join(&self.flatten(id, true), "and"),
            TExprKind::Or(..) => format!("either {}", join(&self.flatten(id, false), "or")),
            TExprKind::Implies(a, b) => {
                format!("if {}, then {}", self.sentence(*a), self.sentence(*b))
            }
            TExprKind::Not(a) => match &self.prog.expr(*a).kind {
                TExprKind::Is(v, tag) => {
                    format!("{} is not {}", self.term(*v), self.variant(*v, *tag))
                }
                _ => format!("it is not true that {}", self.sentence(*a)),
            },
            TExprKind::Is(v, tag) => format!("{} is {}", self.term(*v), self.variant(*v, *tag)),
            TExprKind::CtEq(a, b) => format!(
                "{} equals {} (compared in constant time)",
                self.term(*a),
                self.term(*b)
            ),
            TExprKind::Near(a, b, tol) => format!(
                "{} is within {} of {}",
                self.term(*a),
                self.term(*tol),
                self.term(*b)
            ),
            TExprKind::Quantified {
                forall,
                var,
                lo,
                hi,
                body,
            } => {
                let name = &self.f.locals[var.0 as usize].name;
                let range = match (&self.prog.expr(*lo).kind, &self.prog.expr(*hi).kind) {
                    (TExprKind::Int(0), TExprKind::Len(a)) => {
                        format!("index {name} of {}", self.term(*a))
                    }
                    _ => format!(
                        "{name} from {} up to {} (not included)",
                        self.term(*lo),
                        self.term(*hi)
                    ),
                };
                let which = if *forall { "every" } else { "some" };
                format!("for {which} {range}, {}", self.sentence(*body))
            }
            TExprKind::Local(_) | TExprKind::Field(..) => format!("{} is true", self.term(id)),
            _ => format!("{} holds", self.code(id)),
        }
    }

    /// `a <= b < c` and longer chains.
    fn chain(&self, items: &[TExprId], ops: &[CmpOp]) -> String {
        let t: Vec<String> = items.iter().map(|i| self.term(*i)).collect();
        match ops {
            [CmpOp::Le, CmpOp::Le] => {
                format!("{} is between {} and {}, inclusive", t[1], t[0], t[2])
            }
            [CmpOp::Le, CmpOp::Lt] => {
                format!("{} is at least {} and less than {}", t[1], t[0], t[2])
            }
            [CmpOp::Lt, CmpOp::Lt] => format!("{} is strictly between {} and {}", t[1], t[0], t[2]),
            [CmpOp::Lt, CmpOp::Le] => {
                format!("{} is greater than {} and at most {}", t[1], t[0], t[2])
            }
            _ => {
                let mut out = format!("{} {} {}", t[0], verb(ops[0]), t[1]);
                for (op, next) in ops[1..].iter().zip(&t[2..]) {
                    out += &format!(", which {} {next}", verb(*op));
                }
                out
            }
        }
    }

    /// The operands of a run of `and` (or of `or`), as clauses.
    fn flatten(&self, id: TExprId, and: bool) -> Vec<String> {
        match &self.prog.expr(id).kind {
            TExprKind::And(a, b) if and => {
                let mut v = self.flatten(*a, and);
                v.extend(self.flatten(*b, and));
                v
            }
            TExprKind::Or(a, b) if !and => {
                let mut v = self.flatten(*a, and);
                v.extend(self.flatten(*b, and));
                v
            }
            _ => vec![self.sentence(id)],
        }
    }

    /// How to say that a value is variant `tag` of its type.
    fn variant(&self, value: TExprId, tag: u32) -> String {
        match &self.prog.expr(value).ty {
            Ty::Option(_) if tag == 0 => "None".into(),
            Ty::Option(_) => "Some value".into(),
            Ty::Result(..) if tag == 0 => "Ok".into(),
            Ty::Result(..) => "an error (Err)".into(),
            Ty::Sum(id) => match self.prog.type_def(*id) {
                TypeDef::Sum { variants, .. } => format!("a {}", variants[tag as usize].name),
                _ => format!("variant {tag}"),
            },
            _ => format!("variant {tag}"),
        }
    }

    /// A value as a noun phrase.
    fn term(&self, id: TExprId) -> String {
        match &self.prog.expr(id).kind {
            TExprKind::Local(l) if *l == self.f.result => "the result".into(),
            // Only the value of an `unsafe:` block has this name besides.
            TExprKind::Local(l) if self.f.locals[l.0 as usize].name == "result" => {
                "the `unsafe` block's value".into()
            }
            TExprKind::Local(l) => match self.f.olds.iter().find(|(o, _)| o == l) {
                Some((_, e)) => {
                    // An array is kept as a copy (veree-check order.rs).
                    let kept = match &self.prog.expr(*e).kind {
                        TExprKind::Clone(place) => *place,
                        _ => *e,
                    };
                    format!("{} on entry", self.term(kept))
                }
                None => self.f.locals[l.0 as usize].name.clone(),
            },
            TExprKind::Len(a) => format!("the length of {}", self.term(*a)),
            TExprKind::Steps => "the work done (loop iterations and calls)".into(),
            TExprKind::Unwrap(a) => self.term(*a),
            TExprKind::Arith(op @ (ArithOp::Add | ArithOp::Sub), a, b)
                if self.plain(*a) && self.plain(*b) =>
            {
                let word = if *op == ArithOp::Add { "plus" } else { "minus" };
                format!("{} {word} {}", self.term(*a), self.term(*b))
            }
            TExprKind::Field(base, i) if self.is_result(*base) => {
                format!("the result's {}", self.field(*base, *i))
            }
            _ => self.code(id),
        }
    }

    /// Whether a term reads as words rather than quoted code, so it can
    /// stand in a sum.
    fn plain(&self, id: TExprId) -> bool {
        !self.term(id).contains('`')
    }

    fn is_result(&self, id: TExprId) -> bool {
        matches!(self.prog.expr(id).kind, TExprKind::Local(l) if l == self.f.result)
    }

    fn field(&self, base: TExprId, i: u32) -> String {
        match &self.prog.expr(base).ty {
            Ty::Struct(id) => match self.prog.type_def(*id) {
                TypeDef::Struct { fields, .. } => fields[i as usize].name.clone(),
                _ => i.to_string(),
            },
            _ => i.to_string(),
        }
    }

    /// The source text of an expression: plain if it is a simple name,
    /// field or element (`xs[j]`), in backticks otherwise.
    fn code(&self, id: TExprId) -> String {
        let span = self.prog.expr(id).span;
        let file = self.sources.file_of(span.start);
        let (a, b) = (
            file.local(span.start) as usize,
            file.local(span.end) as usize,
        );
        let raw = file.text.get(a..b).unwrap_or("?");
        let text = one_line(raw);
        let simple = text
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']' | '-'));
        if simple { text } else { format!("`{text}`") }
    }
}

/// `Queue.put[Str]` → `Queue.put`; `first[i64]` → `first`.
fn template_name(name: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in name.chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn verb(op: CmpOp) -> &'static str {
    match op {
        CmpOp::Eq => "equals",
        CmpOp::Ne => "does not equal",
        CmpOp::Lt => "is less than",
        CmpOp::Le => "is at most",
        CmpOp::Gt => "is greater than",
        CmpOp::Ge => "is at least",
    }
}

/// `a`, `a and b`, `a, b and c`; `a, b, or c` (a comma before `or`
/// keeps it apart from an `and` inside one of the clauses).
fn join(parts: &[String], word: &str) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [a, b] => format!("{a} {word} {b}"),
        [init @ .., last] if word == "or" => format!("{}, or {last}", init.join(", ")),
        [init @ .., last] => format!("{} {word} {last}", init.join(", ")),
    }
}
