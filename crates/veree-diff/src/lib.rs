//! `veree diff old.vr new.vr`: code changes and spec changes, reported
//! apart. A spec change that weakens an `ensures` or strengthens a
//! `requires` is marked for review; the prover decides which changes do
//! (ask.rs). The report ends with the smallest version bump the changes
//! allow, by the spec's table: major for a removed public declaration, a
//! changed signature, a weaker `ensures`, a stronger `requires` or a new
//! effect; minor for a new public declaration or a spec that only got
//! more useful; patch for everything else.

mod ask;
mod spec;

pub use ask::{Ask, Question};
pub use spec::{FnSpec, Spec, specs};

use std::fmt::Write;

/// What the prover said about a question.
#[derive(Clone, Debug, PartialEq)]
pub enum Answer {
    /// The implication holds.
    Holds,
    /// It does not; with the values that break it, when known.
    Fails(Option<String>),
    /// Not decided (why).
    Unknown(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Bump {
    None,
    Patch,
    Minor,
    Major,
}

impl Bump {
    pub fn as_str(self) -> &'static str {
        match self {
            Bump::None => "none",
            Bump::Patch => "patch",
            Bump::Minor => "minor",
            Bump::Major => "major",
        }
    }
}

/// The questions to ask about the functions in both files whose
/// contracts changed.
pub fn questions(old: &Spec, new: &Spec) -> Vec<Question> {
    let mut out = Vec::new();
    for n in &new.fns {
        let Some(o) = old.fns.iter().find(|o| o.name == n.name) else {
            continue;
        };
        if ask::unaskable(o, n).is_some() {
            continue;
        }
        let mut asks = Vec::new();
        if o.requires != n.requires {
            asks.extend([Ask::RequiresNotStronger, Ask::RequiresNotWeaker]);
        }
        if o.ensures != n.ensures {
            asks.extend([Ask::EnsuresNotWeaker, Ask::EnsuresNotStronger]);
        }
        for a in asks {
            out.push(ask::question(o, n, a, out.len() + 1));
        }
    }
    out
}

struct Report {
    spec: String,
    code: String,
    bump: Bump,
}

impl Report {
    /// A change to declaration `name`; on a private one, a patch at most.
    fn note(&mut self, spec: bool, public: bool, bump: Bump, line: &str) {
        let out = if spec { &mut self.spec } else { &mut self.code };
        let _ = writeln!(out, "  {line}");
        let bump = if public { bump } else { bump.min(Bump::Patch) };
        self.bump = self.bump.max(bump);
    }
}

/// The report for two files' specs, given each question's answer (in the
/// order of [`questions`]).
pub fn report(old: &Spec, new: &Spec, questions: &[Question], answers: &[Answer]) -> String {
    compare(old, new, questions, answers).0
}

/// The report and the version bump it names.
pub fn compare(
    old: &Spec,
    new: &Spec,
    questions: &[Question],
    answers: &[Answer],
) -> (String, Bump) {
    let mut r = Report {
        spec: String::new(),
        code: String::new(),
        bump: Bump::None,
    };
    let answer = |function: &str, ask: Ask| {
        questions
            .iter()
            .zip(answers)
            .find(|(q, _)| q.function == function && q.ask == ask)
            .map(|(_, a)| a.clone())
    };
    for o in &old.fns {
        if !new.fns.iter().any(|n| n.name == o.name) {
            let what = if o.public {
                "public function"
            } else {
                "function"
            };
            r.note(
                true,
                o.public,
                Bump::Major,
                &format!("{}: {what} removed", o.name),
            );
        }
    }
    for n in &new.fns {
        let Some(o) = old.fns.iter().find(|o| o.name == n.name) else {
            let what = if n.public {
                "public function"
            } else {
                "function"
            };
            r.note(
                true,
                n.public,
                Bump::Minor,
                &format!("{}: {what} added", n.name),
            );
            continue;
        };
        let public = n.public || o.public;
        if o.public && !n.public {
            r.note(
                true,
                true,
                Bump::Major,
                &format!("{}: no longer public", n.name),
            );
        }
        if o.signature() != n.signature() {
            let line = format!(
                "{}: signature changed\n      before: {}\n      after:  {}",
                n.name,
                o.signature(),
                n.signature()
            );
            r.note(true, public, Bump::Major, &line);
        }
        for e in n.effects.iter().filter(|e| !o.effects.contains(e)) {
            r.note(
                true,
                public,
                Bump::Major,
                &format!("{}: new effect `{e}` [review]", n.name),
            );
        }
        for e in o.effects.iter().filter(|e| !n.effects.contains(e)) {
            r.note(
                true,
                public,
                Bump::Minor,
                &format!("{}: effect `{e}` removed", n.name),
            );
        }
        if o.alloc != n.alloc {
            let line = format!("{}: allocation contract changed [review]", n.name);
            r.note(true, public, Bump::Major, &line);
        }
        if o.stack != n.stack {
            stack_change(&mut r, o, n, public);
        }
        let why = ask::unaskable(o, n);
        if o.requires != n.requires {
            let verdict = verdict(
                why,
                answer(&n.name, Ask::RequiresNotStronger),
                answer(&n.name, Ask::RequiresNotWeaker),
                ("stronger", "weaker"),
            );
            contract_change(
                &mut r,
                n,
                public,
                "requires",
                &o.requires,
                &n.requires,
                verdict,
            );
        }
        if o.ensures != n.ensures {
            let verdict = verdict(
                why,
                answer(&n.name, Ask::EnsuresNotWeaker),
                answer(&n.name, Ask::EnsuresNotStronger),
                ("weaker", "stronger"),
            );
            contract_change(
                &mut r, n, public, "ensures", &o.ensures, &n.ensures, verdict,
            );
        }
        if o.body != n.body {
            r.note(
                false,
                public,
                Bump::Patch,
                &format!("{}: body changed", n.name),
            );
        }
    }
    for o in &old.types {
        match new.types.iter().find(|n| n.name == o.name) {
            None => r.note(
                true,
                o.public,
                Bump::Major,
                &format!("{}: type removed", o.name),
            ),
            Some(n) if n.text != o.text => {
                let public = n.public || o.public;
                r.note(
                    true,
                    public,
                    Bump::Major,
                    &format!("{}: type changed", n.name),
                );
            }
            Some(_) => {}
        }
    }
    for n in &new.types {
        if !old.types.iter().any(|o| o.name == n.name) {
            r.note(
                true,
                n.public,
                Bump::Minor,
                &format!("{}: type added", n.name),
            );
        }
    }
    let mut out = String::new();
    if r.spec.is_empty() && r.code.is_empty() {
        out.push_str("no changes\n");
    }
    if !r.spec.is_empty() {
        out.push_str("spec changes:\n");
        out.push_str(&r.spec);
    }
    if !r.code.is_empty() {
        out.push_str("code changes:\n");
        out.push_str(&r.code);
    }
    let _ = writeln!(out, "version bump: {}", r.bump.as_str());
    (out, r.bump)
}

/// What became of a contract: the word for it, its bump, whether it needs
/// review, and an example input that shows the difference.
struct Verdict {
    word: String,
    bump: Bump,
    review: bool,
    example: Option<String>,
}

/// Judge a contract change from the answers to "did it not get <bad>?"
/// and "did it not get <good>?".
fn verdict(
    why: Option<&str>,
    not_bad: Option<Answer>,
    not_good: Option<Answer>,
    (bad, good): (&str, &str),
) -> Verdict {
    let undecided = |reason: String| Verdict {
        word: format!("changed, not decided: {reason}"),
        bump: Bump::Major,
        review: true,
        example: None,
    };
    if let Some(reason) = why {
        return undecided(reason.to_string());
    }
    match (not_bad, not_good) {
        (Some(Answer::Holds), Some(Answer::Holds)) => Verdict {
            word: "reworded, same meaning".into(),
            bump: Bump::Patch,
            review: false,
            example: None,
        },
        (Some(Answer::Holds), Some(Answer::Fails(e))) => Verdict {
            word: good.into(),
            bump: Bump::Minor,
            review: false,
            example: e,
        },
        (Some(Answer::Fails(e)), Some(Answer::Holds)) => Verdict {
            word: bad.into(),
            bump: Bump::Major,
            review: true,
            example: e,
        },
        (Some(Answer::Fails(e)), Some(Answer::Fails(_))) => Verdict {
            word: format!("changed, neither {bad} nor {good}"),
            bump: Bump::Major,
            review: true,
            example: e,
        },
        (Some(Answer::Unknown(why)), _) | (_, Some(Answer::Unknown(why))) => undecided(why),
        _ => undecided("not asked".into()),
    }
}

/// `ensures stack <= N` came, went or moved.
fn stack_change(r: &mut Report, o: &FnSpec, n: &FnSpec, public: bool) {
    let bytes = |s: &Option<String>| s.as_ref()?.parse::<u64>().ok();
    let bump = match (bytes(&o.stack), bytes(&n.stack)) {
        (None, Some(_)) => Bump::Minor,
        (Some(a), Some(b)) if b < a => Bump::Minor,
        _ => Bump::Major,
    };
    let review = if bump == Bump::Major { " [review]" } else { "" };
    let line = format!("{}: stack contract changed{review}", n.name);
    r.note(true, public, bump, &line);
}

fn contract_change(
    r: &mut Report,
    f: &FnSpec,
    public: bool,
    kind: &str,
    old: &[String],
    new: &[String],
    v: Verdict,
) {
    let show = |c: &[String]| {
        if c.is_empty() {
            "(none)".to_string()
        } else {
            c.join(" and ")
        }
    };
    let mark = if v.review { " [review]" } else { "" };
    let mut line = format!(
        "{}: {kind} {}{mark}\n      before: {}\n      after:  {}",
        f.name,
        v.word,
        show(old),
        show(new)
    );
    if let Some(e) = v.example {
        line.push_str(&format!("\n      for example: {e}"));
    }
    r.note(true, public, v.bump, &line);
}
