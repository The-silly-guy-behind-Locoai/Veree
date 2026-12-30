//! The loops and calls of random functions.

use super::program::{At, Guesser, Kind, Name};

impl Guesser {
    /// A call that changes `place`.
    pub(super) fn lend(&mut self, place: &str) -> String {
        let (f, by) = (
            self.pick(&["nudge", "put"]),
            self.pick(&["-1", "1", "2", "5"]),
        );
        format!("{f}(&mut {place}, {by})")
    }

    /// A loop with guessed invariants.
    pub(super) fn repeat(&mut self, scope: &[Name], more: usize, depth: usize) -> String {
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
        let (head, last) = match (self.below(6), xs) {
            (0 | 3, Some(xs)) => (format!("{pad}for {name} in {xs}:\n"), String::new()),
            (1, Some(xs)) => (format!("{pad}for {name} in 0..{xs}.len:\n"), String::new()),
            (1, None) => (format!("{pad}for {name} in 0..4:\n"), String::new()),
            // An array made for the loop.
            (5, _) => (format!("{pad}for {name} in fill(2):\n"), String::new()),
            // A condition that changes what it asks about.
            (4, _) => (
                format!("{pad}var {name} = 0\n{pad}for nudge(&mut {name}, 1) < 4:\n"),
                format!("{pad}    decreases 4 - {name}\n"),
            ),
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
    pub(super) fn call(&mut self, scope: &[Name]) -> Option<String> {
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
