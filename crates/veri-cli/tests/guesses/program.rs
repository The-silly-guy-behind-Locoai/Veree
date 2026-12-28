//! Random functions over integers, arrays, a struct and an `Option`, with
//! guessed contracts. Every program passes the checker.

/// The program made from `seed`: always the same one.
pub fn program(seed: u64) -> String {
    let mut g = Guesser {
        state: (seed + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15),
        names: 0,
        helper: None,
    };
    let mut out = String::from("@level sketch\n\ntype P:\n    x: i64\n    ys: [i64]\n\n");
    out += &g.function("helper");
    out += &g.function("last");
    out + "fn main(): print(\"ok\")\n"
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    /// `&[i64]`, `&mut [i64]` and a local array.
    Shared,
    Lent,
    Own,
    Struct,
    Maybe,
}

#[derive(Clone)]
struct Name {
    name: String,
    kind: Kind,
    /// A local that can be assigned.
    var: bool,
}

struct Guesser {
    state: u64,
    names: usize,
    /// The parameters of the function before this one.
    helper: Option<Vec<Kind>>,
}

/// Whether a contract speaks about the end of the function.
#[derive(Clone, Copy, PartialEq)]
enum At {
    Inside,
    End,
}

impl Guesser {
    fn below(&mut self, n: usize) -> usize {
        self.state ^= self.state << 13;
        self.state ^= self.state >> 7;
        self.state ^= self.state << 17;
        ((self.state >> 11) % n as u64) as usize
    }

    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }

    fn pick<'t>(&mut self, from: &[&'t str]) -> &'t str {
        from[self.below(from.len())]
    }

    fn name(&mut self, letter: char) -> String {
        self.names += 1;
        format!("{letter}{}", self.names)
    }

    fn function(&mut self, name: &str) -> String {
        const KINDS: [Kind; 8] = [
            Kind::Int,
            Kind::Int,
            Kind::Int,
            Kind::Shared,
            Kind::Lent,
            Kind::Struct,
            Kind::Struct,
            Kind::Maybe,
        ];
        let mut scope: Vec<Name> = Vec::new();
        for _ in 0..1 + self.below(3) {
            let kind = KINDS[self.below(KINDS.len())];
            let name = self.name('p');
            scope.push(Name {
                name,
                kind,
                var: false,
            });
        }
        let params: Vec<String> = scope
            .iter()
            .map(|n| {
                let ty = match n.kind {
                    Kind::Int => "i64",
                    Kind::Shared => "&[i64]",
                    Kind::Lent => "&mut [i64]",
                    Kind::Own => "[i64]",
                    Kind::Struct => "&mut P",
                    Kind::Maybe => "Option[i64]",
                };
                format!("{}: {ty}", n.name)
            })
            .collect();
        let mut out = format!("fn {name}({}) -> i64:\n", params.join(", "));
        for n in &scope {
            let line = match n.kind {
                Kind::Int => format!("-9 <= {} <= {}", n.name, 5 + self.below(30)),
                Kind::Struct => format!("-99 <= {}.x <= 99", n.name),
                Kind::Shared | Kind::Lent if self.chance(40) => format!("{}.len > 0", n.name),
                _ => continue,
            };
            out += &format!("    requires {line}\n");
        }
        for _ in 0..2 + self.below(3) {
            out += &format!("    ensures {}\n", self.claim(&scope, At::End));
        }
        let kinds = scope.iter().map(|n| n.kind).collect();
        out += &self.block(&mut scope, 2, 1, false);
        if self.chance(35) {
            let (c, v) = (self.condition(&scope), self.term(&scope, At::Inside));
            out += &format!("    if {c}: return {v}\n");
        }
        out += &format!("    {}\n\n", self.term(&scope, At::Inside));
        self.helper = Some(kinds);
        out
    }

    /// The integers that can be named.
    fn integers(&self, scope: &[Name], at: At) -> Vec<String> {
        let mut out = Vec::new();
        for Name { name, kind, .. } in scope {
            let parts: &[&str] = match kind {
                Kind::Int => &[""],
                Kind::Shared | Kind::Lent | Kind::Own => &[".len"],
                Kind::Struct => &[".x", ".ys.len"],
                Kind::Maybe => &[],
            };
            for part in parts {
                out.push(format!("{name}{part}"));
                if at == At::End && matches!(kind, Kind::Lent | Kind::Struct) {
                    out.push(format!("old({name}{part})"));
                }
            }
        }
        if at == At::End {
            out.extend(["result".to_string(), "result".into()]);
        }
        out
    }

    fn arrays(&self, scope: &[Name], changed: bool) -> Vec<String> {
        let mut out = Vec::new();
        for n in scope {
            match n.kind {
                Kind::Shared if changed => {}
                Kind::Shared | Kind::Lent | Kind::Own => out.push(n.name.clone()),
                Kind::Struct => out.push(format!("{}.ys", n.name)),
                _ => {}
            }
        }
        out
    }

    fn one_of(&mut self, from: &[String]) -> Option<String> {
        (!from.is_empty()).then(|| from[self.below(from.len())].clone())
    }

    fn atom(&mut self, scope: &[Name], at: At) -> String {
        let from = self.integers(scope, at);
        match self.one_of(&from) {
            Some(a) if self.chance(75) => a,
            _ => self.pick(&["0", "1", "2", "3", "5", "10"]).to_string(),
        }
    }

    fn term(&mut self, scope: &[Name], at: At) -> String {
        let a = self.atom(scope, at);
        if self.chance(60) {
            return a;
        }
        let op = self.pick(&["+", "-", "+", "-", "*"]);
        format!("{a} {op} {}", self.atom(scope, at))
    }

    fn condition(&mut self, scope: &[Name]) -> String {
        let op = self.pick(&["<", ">", "<=", ">=", "==", "!="]);
        let (a, b) = (self.term(scope, At::Inside), self.atom(scope, At::Inside));
        format!("{a} {op} {b}")
    }

    /// Something that may hold, or not.
    fn claim(&mut self, scope: &[Name], at: At) -> String {
        let op = self.pick(&["==", "<=", ">=", "<", ">", "!=", "<=", ">="]);
        let (a, b) = (self.term(scope, at), self.atom(scope, at));
        let arrays = self.arrays(scope, false);
        if let Some(xs) = self.one_of(&arrays)
            && self.chance(35)
        {
            let each = self.pick(&["k", "k", "0", "10"]);
            return match self.below(4) {
                0 => format!("forall k in 0..{xs}.len: {xs}[k] {op} {each}"),
                1 => format!("forall k in 0..{xs}.len: {xs}[k] {op} {b}"),
                2 => format!("{xs}.len > 1 implies {xs}[1] {op} {a}"),
                _ => format!("{xs}.len > 0 implies {xs}[0] {op} {a}"),
            };
        }
        let whole: Vec<String> = scope
            .iter()
            .filter(|n| matches!(n.kind, Kind::Lent | Kind::Struct))
            .map(|n| match n.kind {
                Kind::Struct => format!("{}.ys", n.name),
                _ => n.name.clone(),
            })
            .collect();
        if let (At::End, Some(xs)) = (at, self.one_of(&whole))
            && self.chance(15)
        {
            return format!("{xs} == old({xs})");
        }
        if let Some(o) = scope.iter().find(|n| n.kind == Kind::Maybe)
            && self.chance(30)
        {
            let is = self.pick(&["Some", "None"]);
            return format!("{} is {is} implies {a} {op} {b}", o.name);
        }
        if self.chance(25) {
            let link = self.pick(&["implies", "or", "and"]);
            return format!("{b} {op} 3 {link} {a} {op} {}", self.atom(scope, at));
        }
        format!("{a} {op} {b}")
    }

    /// Statements at `depth`, holding at most `more` levels of blocks.
    fn block(&mut self, outer: &mut Vec<Name>, more: usize, depth: usize, looped: bool) -> String {
        let mut own = outer.clone();
        let mut out = String::new();
        for _ in 0..2 + self.below(2) {
            out += &self.statement(&mut own, more, depth, looped);
        }
        // Its value must not be taken for the block's.
        let claim = self.claim(&own, At::Inside);
        out += &format!("{}assert {claim}\n", "    ".repeat(depth));
        if depth == 1 {
            *outer = own;
        }
        out
    }

    fn statement(
        &mut self,
        scope: &mut Vec<Name>,
        more: usize,
        depth: usize,
        looped: bool,
    ) -> String {
        let pad = "    ".repeat(depth);
        let value = self.term(scope, At::Inside);
        let arrays = self.arrays(scope, true);
        let changed = self.one_of(&arrays);
        match (self.below(12), changed) {
            (0 | 1, _) => {
                let vars: Vec<String> = scope
                    .iter()
                    .filter(|n| n.var && n.kind == Kind::Int)
                    .map(|n| n.name.clone())
                    .chain(self.structs(scope))
                    .collect();
                let Some(v) = self.one_of(&vars) else {
                    return self.local(scope, &pad, value);
                };
                format!("{pad}{v} {} {value}\n", self.pick(&["=", "+=", "-="]))
            }
            (2, Some(xs)) => format!("{pad}{xs}.push({value})\n"),
            (3, Some(xs)) => {
                let i = match self.below(3) {
                    0 => "0".into(),
                    1 => format!("{xs}.len - 1"),
                    _ => self.atom(scope, At::Inside),
                };
                let guard = format!("if 0 <= {i} and {i} < {xs}.len: ");
                let guard = if self.chance(80) { &guard } else { "" };
                format!("{pad}{guard}{xs}[{i}] = {value}\n")
            }
            (4 | 5, _) if more > 0 => {
                let c = self.condition(scope);
                let mut out = format!("{pad}if {c}:\n");
                out += &self.block(scope, more - 1, depth + 1, looped);
                if self.chance(50) {
                    out += &format!("{pad}else:\n");
                    out += &self.block(scope, more - 1, depth + 1, looped);
                }
                out
            }
            (6 | 7 | 10 | 11, _) if more > 0 => self.repeat(scope, more, depth),
            (8, _) if looped => {
                let (c, way) = (self.condition(scope), self.pick(&["break", "continue"]));
                format!("{pad}if {c}: {way}\n")
            }
            (9, _) => {
                let call = self.call(scope).unwrap_or(value);
                self.local(scope, &pad, call)
            }
            _ => self.local(scope, &pad, value),
        }
    }

    fn structs(&self, scope: &[Name]) -> Vec<String> {
        let structs = scope.iter().filter(|n| n.kind == Kind::Struct);
        structs.map(|n| format!("{}.x", n.name)).collect()
    }

    fn local(&mut self, scope: &mut Vec<Name>, pad: &str, value: String) -> String {
        let name = self.name('v');
        let arrays = self.arrays(scope, false);
        let (kind, text) = match self.one_of(&arrays) {
            Some(xs) if self.chance(20) => (Kind::Own, format!("{xs}.clone()")),
            _ if self.chance(15) => (Kind::Own, format!("[{value}, 1]")),
            _ => (Kind::Int, value),
        };
        let ty = if kind == Kind::Own { "[i64]" } else { "i64" };
        scope.push(Name {
            name: name.clone(),
            kind,
            var: true,
        });
        format!("{pad}var {name}: {ty} = {text}\n")
    }

    /// A loop with guessed invariants.
    fn repeat(&mut self, scope: &[Name], more: usize, depth: usize) -> String {
        let pad = "    ".repeat(depth);
        let name = self.name('i');
        let mut inner = scope.to_vec();
        inner.push(Name {
            name: name.clone(),
            kind: Kind::Int,
            var: false,
        });
        let arrays = self.arrays(scope, false);
        let xs = self.one_of(&arrays);
        let (head, last) = match (self.below(4), xs) {
            (0 | 3, Some(xs)) => (format!("{pad}for {name} in {xs}:\n"), String::new()),
            (1, Some(xs)) => (format!("{pad}for {name} in 0..{xs}.len:\n"), String::new()),
            (1, None) => (format!("{pad}for {name} in 0..4:\n"), String::new()),
            _ => (
                format!(
                    "{pad}var {name} = {}\n{pad}for {name} > 0:\n",
                    self.below(6)
                ),
                format!("{pad}    decreases {name}\n{pad}    {name} -= 1\n"),
            ),
        };
        let mut out = head;
        for _ in 0..self.below(4) {
            out += &format!("{pad}    invariant {}\n", self.claim(&inner, At::Inside));
        }
        out += &last;
        out + &self.block(&mut inner, more - 1, depth + 1, true)
    }

    /// A call of the function before, if there is something to give it.
    fn call(&mut self, scope: &[Name]) -> Option<String> {
        let mut args: Vec<String> = Vec::new();
        for kind in self.helper.clone()? {
            let same = |n: &&Name| match kind {
                Kind::Lent => n.kind == Kind::Lent,
                Kind::Shared => matches!(n.kind, Kind::Shared | Kind::Lent),
                _ => n.kind == kind,
            };
            let arg = match kind {
                Kind::Int => self.atom(scope, At::Inside),
                _ => scope.iter().find(same)?.name.clone(),
            };
            args.push(match kind {
                Kind::Lent | Kind::Struct => format!("&mut {arg}"),
                Kind::Shared => format!("&{arg}"),
                _ => arg,
            });
        }
        // What is lent to be changed can be named once.
        let lent: Vec<&str> = args
            .iter()
            .filter_map(|a| a.strip_prefix("&mut "))
            .collect();
        let named = |l: &str| args.iter().filter(|a| a.contains(l)).count();
        (!lent.iter().any(|l| named(l) > 1)).then(|| format!("helper({})", args.join(", ")))
    }
}
