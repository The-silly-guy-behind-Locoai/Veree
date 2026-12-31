//! The commands that write a package's files: `veree approve` changes its
//! manifest, `veree new` makes a new package.

use std::path::Path;

/// `veree approve dep effect`: allow `dep` the effect in the manifest at
/// `path`.
pub fn approve(path: &Path, dep: &str, effect: &str) -> crate::Outcome {
    let fail = |msg: String| crate::Outcome {
        stderr: format!("error: {msg}\n"),
        code: crate::EXIT_ERRORS,
        ..crate::Outcome::default()
    };
    if !veree_check::EFFECTS.contains(&effect) {
        let all: Vec<String> = veree_check::EFFECTS
            .iter()
            .map(|e| format!("`{e}`"))
            .collect();
        return fail(format!(
            "`{effect}` is not an effect; the effects are {}",
            all.join(", ")
        ));
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => return fail(format!("cannot read {}: {e}", path.display())),
    };
    let new = match crate::edit::approve(&text, dep, effect) {
        Ok(new) => new,
        Err(msg) => return fail(msg),
    };
    match std::fs::write(path, new) {
        Ok(()) => crate::Outcome::ok(format!(
            "{}: `{dep}` may now use `{effect}`\n",
            path.display()
        )),
        Err(e) => fail(format!("cannot write {}: {e}", path.display())),
    }
}

/// The files of `veree new --web`: an app with routes, a table, a form,
/// tests and a theme of its own.
pub const WEB_MAIN: &str = include_str!("../templates/web/main.vr");
pub const WEB_THEME: &str = include_str!("../templates/web/theme.vr");
/// What a web app keeps out of version control: its key and its database.
pub const WEB_IGNORED: &str = ".veree/packages/\nsession.key\n*.db\n";

/// `veree new name`: a folder `name` with a manifest and a main file that
/// checks, runs and passes `veree test`.
pub fn new_package(dir: &Path) -> crate::Outcome {
    create_package(dir, false)
}

/// `veree new --web name`: the same, holding a web app.
pub fn new_web_package(dir: &Path) -> crate::Outcome {
    create_package(dir, true)
}

fn create_package(dir: &Path, web: bool) -> crate::Outcome {
    let fail = |msg: String| crate::Outcome {
        stderr: format!("error: {msg}\n"),
        code: crate::EXIT_ERRORS,
        ..crate::Outcome::default()
    };
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !veree_parser::is_snake_case(&name) {
        return fail(format!(
            "`{name}` is not a package name: use lower case and `_`, like `my_tool`"
        ));
    }
    if dir.exists() {
        return fail(format!("{} already exists", dir.display()));
    }
    let manifest = format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n");
    let main = "\
# Run with `veree run main.vr`, test with `veree test main.vr`.

## The line the program prints; keep the example in step with it.
fn greeting(who: Str) -> Str:
    examples: greeting(\"Veree\") == \"Hello, Veree!\"
    \"Hello, {who}!\"

fn main(): print(greeting(\"world\"))
";
    let files = if web {
        vec![
            ("main.vr", WEB_MAIN),
            ("theme.vr", WEB_THEME),
            (".gitignore", WEB_IGNORED),
        ]
    } else {
        vec![("main.vr", main), (".gitignore", ".veree/packages/\n")]
    };
    let written = std::fs::create_dir_all(dir).and_then(|()| {
        files
            .iter()
            .try_for_each(|(file, text)| std::fs::write(dir.join(file), text))?;
        std::fs::write(dir.join("veree.toml"), manifest)
    });
    match written {
        Ok(()) => crate::Outcome::ok(format!("created package `{name}` in {}\n", dir.display())),
        Err(e) => fail(format!("cannot create {}: {e}", dir.display())),
    }
}
