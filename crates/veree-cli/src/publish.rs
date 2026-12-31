//! `veree publish <folder>`: release a package. Its public specs are
//! compared with the last release (kept in `.veree/release/` inside the
//! package) the way `veree diff` compares two files, which names the
//! smallest version bump the changes allow. A `veree.toml` still at the
//! released version gets that bump; a version that is too small is
//! refused. Publishing then records the package as the new release.

use crate::manifest::{self, Version};
use crate::{EXIT_ERRORS, Outcome, diff, frontend_with};
use std::fmt::Write;
use std::path::{Path, PathBuf};
use veree_diagnostics::SourceFile;
use veree_diff::Bump;

const RELEASE: &str = ".veree/release";

pub fn publish(dir: &Path) -> Outcome {
    let dir = if dir.ends_with("veree.toml") {
        dir.parent().unwrap_or(Path::new("."))
    } else {
        dir
    };
    let toml = dir.join("veree.toml");
    let Ok(text) = std::fs::read_to_string(&toml) else {
        return failure(format!("{} has no veree.toml", dir.display()));
    };
    let m = match manifest::parse(&text) {
        Ok(m) => m,
        Err((_, msg)) => return failure(format!("veree.toml: {msg}")),
    };
    let files = vr_files(dir, Path::new(""));
    if files.is_empty() {
        return failure(format!("package `{}` has no .vr files", m.name));
    }
    let mut current = Vec::new();
    for rel in &files {
        let path = dir.join(rel);
        let Ok(src) = std::fs::read_to_string(&path) else {
            return failure(format!("cannot read {}", path.display()));
        };
        let file = SourceFile::new(slashed(rel), src).at(&path);
        if let Err((sources, diags)) = frontend_with(&file, true) {
            return Outcome::errors(&diags, &sources, false);
        }
        current.push(file);
    }
    let release = dir.join(RELEASE);
    let released = std::fs::read_to_string(release.join("veree.toml"))
        .ok()
        .and_then(|t| manifest::parse(&t).ok());
    let Some(released) = released else {
        return finish(
            dir,
            &current,
            &text,
            format!("published {} {} (first release)\n", m.name, m.version),
        );
    };
    let (report, bump) = compare(&release, &current);
    let old = released.version;
    let needed = bumped(old, bump);
    let name = &m.name;
    let version = if m.version < old {
        return failure(format!(
            "veree.toml says {name} {}, older than the release {old}",
            m.version
        ));
    } else if bump == Bump::None && m.version == old {
        return failure(format!("nothing changed since {name} {old}"));
    } else if m.version == old {
        needed
    } else if m.version >= needed {
        m.version
    } else {
        return Outcome {
            stdout: report,
            stderr: format!(
                "error: veree.toml says {name} {}, but the changes need a {} bump from {old}: at least {needed}\n  \
                 set `version = \"{needed}\"`, or leave it at {old} and `veree publish` picks it\n",
                m.version,
                bump.as_str()
            ),
            code: EXIT_ERRORS,
        };
    };
    let text = if version == m.version {
        text
    } else {
        text.replacen(
            &format!("version = \"{}\"", m.version),
            &format!("version = \"{version}\""),
            1,
        )
    };
    let why = match bump {
        Bump::None => "no spec or code changes".to_string(),
        b => format!("the changes need a {} bump from {old}", b.as_str()),
    };
    finish(
        dir,
        &current,
        &text,
        format!("{report}published {name} {version}: {why}\n"),
    )
}

/// Every file's changes since the release, and the largest bump.
fn compare(release: &Path, current: &[SourceFile]) -> (String, Bump) {
    let mut out = String::new();
    let mut bump = Bump::None;
    let mut names: Vec<String> = current.iter().map(|f| f.name.clone()).collect();
    for rel in vr_files(release, Path::new("")) {
        let name = slashed(&rel);
        if !names.contains(&name) {
            names.push(name);
        }
    }
    names.sort();
    for name in names {
        let old = std::fs::read_to_string(release.join(&name)).ok();
        let new = current.iter().find(|f| f.name == name);
        if old.as_deref() == new.map(|f| f.text.as_str()) {
            continue;
        }
        let spec = |text: &str| match veree_parser::parse(text) {
            Ok(ast) => veree_diff::specs(&ast, text, 0),
            Err(_) => veree_diff::Spec::default(),
        };
        let empty = veree_diff::Spec::default();
        let (old_spec, new_spec) = (
            old.as_deref().map_or(empty.clone(), spec),
            new.map_or(empty, |f| spec(&f.text)),
        );
        let (text, b) = match new {
            Some(file) => {
                let questions = veree_diff::questions(&old_spec, &new_spec);
                let answers = diff::ask(file, &questions);
                veree_diff::compare(&old_spec, &new_spec, &questions, &answers)
            }
            None => veree_diff::compare(&old_spec, &new_spec, &[], &[]),
        };
        let what = match (&old, new) {
            (None, _) => " (new file)",
            (_, None) => " (file removed)",
            _ => "",
        };
        let _ = writeln!(out, "{name}{what}:");
        for line in text.lines() {
            let _ = writeln!(out, "  {line}");
        }
        bump = bump.max(b);
    }
    (out, bump)
}

/// Write the manifest and record the files as the release.
fn finish(dir: &Path, files: &[SourceFile], manifest: &str, message: String) -> Outcome {
    let release = dir.join(RELEASE);
    let written = (|| -> std::io::Result<()> {
        std::fs::write(dir.join("veree.toml"), manifest)?;
        if release.exists() {
            std::fs::remove_dir_all(&release)?;
        }
        for f in files {
            let path = release.join(&f.name);
            std::fs::create_dir_all(path.parent().unwrap_or(&release))?;
            std::fs::write(path, &f.text)?;
        }
        std::fs::write(release.join("veree.toml"), manifest)
    })();
    match written {
        Ok(()) => Outcome::ok(message),
        Err(e) => failure(format!(
            "cannot record the release in {}: {e}",
            release.display()
        )),
    }
}

fn bumped(v: Version, bump: Bump) -> Version {
    match bump {
        Bump::None => v,
        Bump::Patch => Version {
            patch: v.patch + 1,
            ..v
        },
        Bump::Minor => Version {
            minor: v.minor + 1,
            patch: 0,
            ..v
        },
        Bump::Major => Version {
            major: v.major + 1,
            minor: 0,
            patch: 0,
        },
    }
}

/// The package's .vr files, relative to `root`: not in `.veree`, and not in
/// a folder that is a package of its own.
pub(crate) fn vr_files(root: &Path, rel: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root.join(rel)) else {
        return out;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        let sub = rel.join(&name);
        let path = e.path();
        if path.is_dir() {
            if name != ".veree" && !path.join("veree.toml").exists() {
                out.extend(vr_files(root, &sub));
            }
        } else if path.extension().is_some_and(|x| x == "vr") {
            out.push(sub);
        }
    }
    out.sort();
    out
}

fn slashed(p: &Path) -> String {
    let parts: Vec<String> = p
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    parts.join("/")
}

fn failure(message: String) -> Outcome {
    Outcome {
        stderr: format!("error: {message}\n"),
        code: EXIT_ERRORS,
        ..Outcome::default()
    }
}
