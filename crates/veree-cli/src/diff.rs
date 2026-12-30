//! `veree diff old.vr new.vr` (crates/veree-diff): both files must check;
//! the questions about changed contracts are appended to the new file
//! and proved there.

use crate::{Outcome, frontend_with, load};
use veree_ast::tast::Check;
use veree_diagnostics::SourceFile;
use veree_diff::{Answer, Question};

/// `veree diff <old> <new>`.
pub fn diff(old: &SourceFile, new: &SourceFile) -> Outcome {
    for file in [old, new] {
        if let Err((sources, diags)) = frontend_with(file, false) {
            return Outcome::errors(&diags, &sources, false);
        }
    }
    let spec = |file: &SourceFile| match load::load(file) {
        Ok(p) => veree_diff::specs(&p.asts[0], &p.sources.files[0].text, 0),
        Err(_) => unreachable!("the file checked"),
    };
    let (old_spec, new_spec) = (spec(old), spec(new));
    let questions = veree_diff::questions(&old_spec, &new_spec);
    let answers = ask(new, &questions);
    Outcome::ok(veree_diff::report(
        &old_spec, &new_spec, &questions, &answers,
    ))
}

/// Answer the questions together, or, if they do not check together (an
/// old contract may name something the new file lacks), one at a time.
pub(crate) fn ask(new: &SourceFile, questions: &[Question]) -> Vec<Answer> {
    if questions.is_empty() {
        return Vec::new();
    }
    if let Some(answers) = ask_all(new, questions) {
        return answers;
    }
    questions
        .iter()
        .map(|q| match ask_all(new, std::slice::from_ref(q)) {
            Some(mut a) => a.remove(0),
            None => Answer::Unknown("the old contract does not check in the new file".into()),
        })
        .collect()
}

fn ask_all(new: &SourceFile, questions: &[Question]) -> Option<Vec<Answer>> {
    let mut text = new.text.clone();
    for q in questions {
        text.push('\n');
        text.push_str(&q.source);
    }
    let text = veree_fmt::format_source(&text).ok()?;
    let mut file = SourceFile::new(new.name.clone(), text);
    file.path = new.path.clone();
    let (prog, sources, _) = frontend_with(&file, false).ok()?;
    let asked = |name: &str| name.starts_with("veree_diff_");
    let goals = match veree_prove::prove_only(&prog, &sources, |id| asked(&prog.func(id).name)) {
        Ok(goals) => goals,
        Err(e) => return Some(vec![Answer::Unknown(e); questions.len()]),
    };
    let answers = questions.iter().map(|q| {
        let Some(f) = prog.fns.iter().find(|f| f.name == q.name) else {
            return Answer::Unknown("the question was not built".into());
        };
        let check = Check::Contract(f.ensures[0].cond);
        match goals.iter().find(|g| g.check == check).map(|g| &g.status) {
            Some(veree_prove::Status::Proved) => Answer::Holds,
            Some(veree_prove::Status::Failed(c)) => Answer::Fails(example(&c.inputs)),
            Some(veree_prove::Status::Unknown(why)) => {
                Answer::Unknown(why.clone().unwrap_or_else(|| "the solver gave up".into()))
            }
            Some(veree_prove::Status::Impossible) | None => Answer::Unknown("no proof goal".into()),
        }
    });
    Some(answers.collect())
}

/// Counterexample inputs as `x = 5, result = -1`.
fn example(inputs: &[(String, String)]) -> Option<String> {
    if inputs.is_empty() {
        return None;
    }
    let parts: Vec<String> = inputs
        .iter()
        .map(|(n, v)| {
            let n = match n.as_str() {
                "veree_self" => "self",
                "veree_result" => "result",
                other => other,
            };
            format!("{n} = {v}")
        })
        .collect();
    Some(parts.join(", "))
}
