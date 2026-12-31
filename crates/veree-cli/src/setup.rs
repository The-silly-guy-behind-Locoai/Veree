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

/// `veree new name`: a folder `name` with a manifest and a main file that
/// checks, runs and passes `veree test`.
pub fn new_package(dir: &Path) -> crate::Outcome {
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
    let written = std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(dir.join("veree.toml"), manifest))
        .and_then(|()| std::fs::write(dir.join("main.vr"), main))
        .and_then(|()| std::fs::write(dir.join(".gitignore"), ".veree/packages/\n"));
    match written {
        Ok(()) => crate::Outcome::ok(format!("created package `{name}` in {}\n", dir.display())),
        Err(e) => fail(format!("cannot create {}: {e}", dir.display())),
    }
}
