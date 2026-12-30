//! Random pages: view `App` with integer, array and text states, and a
//! view it shows, with guessed `requires` and `invariant` lines, and
//! buttons and fields among `if`s and `for`s. Every page passes the
//! checker.

/// The page made from `seed`: always the same one.
pub fn page(seed: u64) -> String {
    let mut g = Guesser {
        chooser: Chooser::new(seed),
        names: 0,
        shows: false,
    };
    let part = g.view(true);
    let app = g.view(false);
    format!("@level sketch\n\n{HELPERS}\n{part}\n{app}\nfn main(): print(\"ok\")\n")
}

/// What buttons call to change a state they lend: the prover runs the
/// first in place and knows the others by their contracts.
const HELPERS: &str = "fn raise(n: &mut i64): n += 1

fn put(n: &mut i64, to: i64):
    ensures n == to
    n = to

fn add(xs: &mut [i64], x: i64):
    ensures xs.len == old(xs.len) + 1
    xs.push(x)
";

/// The `requires` or `invariant` that a trap message is about: its word
/// and its text.
pub fn rule(why: &str) -> Option<(&str, &str)> {
    let (what, text) = why.split_once("` failed: ")?;
    let (word, _) = what.split_once(" of `")?;
    (word == "requires" || word == "invariant").then_some((word, text))
}

/// Whether the prover's report `said` is about the rule that failed with
/// the message `why`.
pub fn is_about(why: &str, said: &str) -> bool {
    rule(why)
        .is_some_and(|(word, text)| said.contains(word) && said.ends_with(&format!(": {text}")))
}

/// A generator of choices (xorshift64).
pub struct Chooser {
    state: u64,
}

impl Chooser {
    pub fn new(seed: u64) -> Chooser {
        Chooser {
            state: (seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15),
        }
    }

    fn below(&mut self, n: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        ((self.state >> 11) % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<T: Clone>(&mut self, from: &[T]) -> T {
        from[self.below(from.len())].clone()
    }

    /// Something to do on the page `drawn`: click one of its buttons, or
    /// type in one of its fields.
    pub fn action(&mut self, drawn: &str) -> Option<String> {
        let mut found = Vec::new();
        let mut lines = drawn.lines().map(str::trim).peekable();
        while let Some(line) = lines.next() {
            if let Some(rest) = line.strip_prefix("button \"") {
                found.push(format!("click {}", rest.split('"').next()?));
            }
            if line.starts_with("label ") {
                let label = lines.peek()?.trim_matches('"');
                let text = self.pick(&["a", "é", "7"]);
                found.push(format!("type {label}: {text}"));
            }
        }
        (!found.is_empty()).then(|| self.pick(&found))
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Array,
    Text,
}

#[derive(Clone)]
struct Name {
    name: String,
    kind: Kind,
    state: bool,
}

struct Guesser {
    chooser: Chooser,
    names: usize,
    /// Whether the page shows the other view already.
    shows: bool,
}

impl Guesser {
    fn name(&mut self, letter: char) -> String {
        self.names += 1;
        format!("{letter}{}", self.names)
    }

    /// `view Part(n: i64, xs: [i64]):`, or the page itself.
    fn view(&mut self, part: bool) -> String {
        let mut scope = Vec::new();
        let mut out = String::from("view App():\n");
        if part {
            out = "view Part(n: i64, xs: [i64]):\n".to_string();
            for (name, kind) in [("n", Kind::Int), ("xs", Kind::Array)] {
                scope.push(Name {
                    name: name.into(),
                    kind,
                    state: false,
                });
            }
            for _ in 0..self.chooser.below(3) {
                out += &format!("    requires {}\n", self.promise(&scope));
            }
        }
        let params = scope.clone();
        for _ in 0..1 + self.chooser.below(3) {
            let kind = self
                .chooser
                .pick(&[Kind::Int, Kind::Int, Kind::Array, Kind::Text]);
            let first = match kind {
                Kind::Int if part => self.term(&params),
                Kind::Int => self.chooser.below(5).to_string(),
                Kind::Array => self.array(&params),
                Kind::Text => "\"\"".into(),
            };
            let name = self.name('s');
            out += &format!("    state {name} = {first}\n");
            scope.push(Name {
                name,
                kind,
                state: true,
            });
        }
        let states = scope[params.len()..].to_vec();
        for _ in 0..self.chooser.below(4) {
            out += &format!("    invariant {}\n", self.promise(&states));
        }
        for n in &states {
            if n.kind == Kind::Text {
                out += &format!("    input \"{0}\" bind: {0}\n", n.name);
            }
        }
        out + &self.nodes(&scope, 1, part)
    }

    fn nodes(&mut self, scope: &[Name], depth: usize, part: bool) -> String {
        let pad = "    ".repeat(depth);
        let mut out = String::new();
        for _ in 0..1 + self.chooser.below(3) {
            match self.chooser.below(if depth > 3 { 5 } else { 9 }) {
                0 | 1 => out += &format!("{pad}text \"{{{}}}\"\n", self.term(scope)),
                2..=4 => {
                    let label = self.name('b');
                    out += &format!("{pad}button \"{label}\" on click:\n");
                    out += &self.changes(scope, depth + 1);
                }
                5 | 6 => {
                    out += &format!("{pad}if {}:\n", self.claim(scope));
                    out += &self.nodes(scope, depth + 1, part);
                    if self.chooser.chance(50) {
                        out += &format!("{pad}else:\n{}", self.nodes(scope, depth + 1, part));
                    }
                }
                7 if !part => {
                    let (n, xs) = (self.term(scope), self.array(scope));
                    out += &format!("{pad}Part(n: {n}, xs: {xs})\n");
                    self.shows = true;
                }
                _ => {
                    let name = self.name('i');
                    let over = match self.arrays(scope).first() {
                        _ if self.chooser.chance(30) => self.array(&[]),
                        Some(xs) if self.chooser.chance(50) => xs.clone(),
                        Some(xs) => format!("0..{xs}.len"),
                        None => format!("0..{}", self.chooser.below(4)),
                    };
                    out += &format!("{pad}for {name} in {over}:\n");
                    if self.chooser.chance(40) {
                        let less = self.chooser.below(3);
                        out += &format!("{pad}    text \"{{9 / ({name} - {less})}}\"\n");
                    }
                    let mut inner = scope.to_vec();
                    inner.push(Name {
                        name,
                        kind: Kind::Int,
                        state: false,
                    });
                    out += &self.nodes(&inner, depth + 1, part);
                }
            }
        }
        out
    }

    /// The lines of a click handler.
    fn changes(&mut self, scope: &[Name], depth: usize) -> String {
        let pad = "    ".repeat(depth);
        let mut out = String::new();
        for _ in 0..1 + self.chooser.below(2) {
            if self.chooser.chance(30) {
                out += &format!("{pad}if {}: return\n", self.claim(scope));
            }
            let states: Vec<Name> = scope.iter().filter(|n| n.state).cloned().collect();
            let n = self.chooser.pick(&states);
            let (name, value) = (&n.name, self.term(scope));
            let line = match n.kind {
                Kind::Text => format!("{name} = \"\""),
                Kind::Int => match self.chooser.below(6) {
                    0 => format!("{name} = {value}"),
                    1 => format!("{name} -= {value}"),
                    2 => format!("raise(&mut {name})"),
                    3 => format!("put(&mut {name}, {})", self.chooser.below(4)),
                    _ => format!("{name} += 1"),
                },
                Kind::Array => match self.chooser.below(5) {
                    4 => format!("add(&mut {name}, {})", self.chooser.below(4)),
                    0 => format!("{name}[{}] = {value}", self.term(scope)),
                    1 => format!("{name} = {}", self.array(&[])),
                    _ => format!("{name}.push({value})"),
                },
            };
            if self.chooser.chance(20) {
                let i = self.name('j');
                out += &format!("{pad}for {i} in 0..2: {line}\n");
            } else if self.chooser.chance(50) {
                out += &format!("{pad}if {}: {line}\n", self.claim(scope));
            } else {
                out += &format!("{pad}{line}\n");
            }
        }
        out
    }

    fn arrays(&self, scope: &[Name]) -> Vec<String> {
        let arrays = scope.iter().filter(|n| n.kind == Kind::Array);
        arrays.map(|n| n.name.clone()).collect()
    }

    /// An array: a copy of one that can be named, or one written out.
    fn array(&mut self, scope: &[Name]) -> String {
        let named = self.arrays(scope);
        if !named.is_empty() && self.chooser.chance(70) {
            return format!("{}.clone()", self.chooser.pick(&named));
        }
        let items: Vec<String> = (0..1 + self.chooser.below(3))
            .map(|_| self.chooser.below(4).to_string())
            .collect();
        format!("[{}]", items.join(", "))
    }

    fn term(&mut self, scope: &[Name]) -> String {
        let mut simple = Vec::new();
        for n in scope {
            simple.push(match n.kind {
                Kind::Int => n.name.clone(),
                Kind::Array | Kind::Text => format!("{}.len", n.name),
            });
        }
        let small = self.chooser.below(4).to_string();
        let a = match simple.is_empty() || self.chooser.chance(20) {
            true => small.clone(),
            false => self.chooser.pick(&simple),
        };
        let arrays = self.arrays(scope);
        match self.chooser.below(8) {
            0 | 1 if !arrays.is_empty() => format!("{}[{a}]", self.chooser.pick(&arrays)),
            2 => format!("({a} + {small})"),
            3 => format!("({a} - {small})"),
            4 => {
                let b = self.chooser.pick(&["(1 + {a})", "({a} + 3)", "{a}", "2"]);
                let op = self.chooser.pick(&["/", "%"]);
                format!(
                    "({} {op} {})",
                    6 + self.chooser.below(9),
                    b.replace("{a}", &a)
                )
            }
            _ => a,
        }
    }

    /// A condition for a `requires` or `invariant` line.
    fn promise(&mut self, scope: &[Name]) -> String {
        let arrays = self.arrays(scope);
        if !arrays.is_empty() && self.chooser.chance(30) {
            let xs = self.chooser.pick(&arrays);
            let op = self.chooser.pick(&["<", ">=", "!="]);
            let b = self.term(scope);
            return format!("forall k in 0..{xs}.len: {xs}[k] {op} {b}");
        }
        self.claim(scope)
    }

    fn claim(&mut self, scope: &[Name]) -> String {
        let a = self.term(scope);
        let b = match self.chooser.chance(60) {
            true => self.chooser.below(5).to_string(),
            false => self.term(scope),
        };
        let op = self.chooser.pick(&["<", "<=", ">", ">=", "!=", "=="]);
        if self.chooser.chance(20) {
            return format!("0 <= {a} <= {}", 1 + self.chooser.below(9));
        }
        format!("{a} {op} {b}")
    }
}
