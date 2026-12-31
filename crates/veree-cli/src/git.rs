//! The only place that runs `git`. It takes an argument list, never a
//! shell, and nothing of a repository is checked out or run: files are
//! read out of a bare clone, so no hook, filter or link takes effect.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// A file of a package: its path with `/` between parts, and its bytes.
pub type File = (String, Vec<u8>);

fn run(repo: Option<&Path>, args: &[&str]) -> Result<Vec<u8>, String> {
    let mut git = Command::new("git");
    git.args(["-c", "core.hooksPath=/dev/null"])
        .args(["-c", "core.symlinks=false"])
        .args(["-c", "protocol.ext.allow=never"]);
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
    ] {
        git.env_remove(var);
    }
    if let Some(repo) = repo {
        git.arg("--git-dir").arg(repo);
    }
    let out = git
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "https:ssh:file")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if out.status.success() {
        return Ok(out.stdout);
    }
    let said = String::from_utf8_lossy(&out.stderr);
    Err(said.trim().to_string())
}

/// The names of the tags of the repository at `url`.
pub fn tags(url: &str) -> Result<Vec<String>, String> {
    let out = run(None, &["ls-remote", "--tags", "--refs", "--", url])
        .map_err(|e| format!("cannot read {url}: {e}"))?;
    Ok(String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| l.split_once("\trefs/tags/"))
        .map(|(_, t)| t.to_string())
        .collect())
}

/// A bare clone of `url` in the new folder `into`.
pub fn clone(url: &str, into: &Path) -> Result<(), String> {
    let into = into.to_string_lossy();
    let args = [
        "clone",
        "--quiet",
        "--bare",
        "--no-recurse-submodules",
        "--template=",
        "--",
        url,
        &into,
    ];
    run(None, &args)
        .map(|_| ())
        .map_err(|e| format!("cannot fetch {url}: {e}"))
}

/// The full id of the commit `what` names (a tag's ref, a rev, `HEAD`).
pub fn commit(repo: &Path, what: &str) -> Option<String> {
    let what = format!("{what}^{{commit}}");
    let args = [
        "rev-parse",
        "--verify",
        "--quiet",
        "--end-of-options",
        &what,
    ];
    let out = run(Some(repo), &args).ok()?;
    Some(String::from_utf8_lossy(&out).trim().to_string())
}

/// The files of `commit`, sorted by path. Links, submodules and paths
/// that would leave the folder are refused.
pub fn files(repo: &Path, commit: &str) -> Result<Vec<File>, String> {
    let listed = run(Some(repo), &["ls-tree", "-r", "-z", "--full-tree", commit])?;
    let mut out = Vec::new();
    for entry in listed.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let entry = std::str::from_utf8(entry).map_err(|_| "a file name is not UTF-8")?;
        let (head, path) = entry.split_once('\t').ok_or("git listed a file oddly")?;
        let mut words = head.split(' ');
        let (mode, id) = (words.next(), words.nth(1).unwrap_or(""));
        match mode {
            Some("100644" | "100755") => {}
            Some("120000") => return Err(format!("{path} is a symbolic link")),
            _ => return Err(format!("{path} is a submodule")),
        }
        if !stays_inside(path) {
            return Err(format!("the path `{path}` leaves the package's folder"));
        }
        if path.rsplit('/').next() != Some(".DS_Store") {
            out.push((
                path.to_string(),
                run(Some(repo), &["cat-file", "blob", id])?,
            ));
        }
    }
    out.sort();
    Ok(out)
}

fn stays_inside(path: &str) -> bool {
    !path.contains('\\')
        && path.split('/').all(|part| {
            !part.is_empty() && part != "." && part != ".." && !part.eq_ignore_ascii_case(".git")
        })
}

/// The files of a fetched folder, as [`files`] lists them.
pub fn on_disk(root: &Path) -> Result<Vec<File>, String> {
    let mut out = Vec::new();
    let mut folders = vec![PathBuf::new()];
    while let Some(rel) = folders.pop() {
        let cannot = |e: std::io::Error| format!("cannot read {}: {e}", root.join(&rel).display());
        for entry in std::fs::read_dir(root.join(&rel)).map_err(cannot)? {
            let entry = entry.map_err(cannot)?;
            let sub = rel.join(entry.file_name());
            let kind = entry.file_type().map_err(cannot)?;
            if kind.is_symlink() {
                return Err(format!("{} is a symbolic link", sub.display()));
            }
            if kind.is_dir() {
                folders.push(sub);
            } else if entry.file_name() != ".DS_Store" {
                let data = std::fs::read(root.join(&sub)).map_err(cannot)?;
                let parts: Vec<_> = sub.iter().map(|p| p.to_string_lossy()).collect();
                out.push((parts.join("/"), data));
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The SHA-256 of sorted files: each path, then its length and bytes.
pub fn hash(files: &[File]) -> String {
    let mut all = Vec::new();
    for (path, data) in files {
        all.extend(path.as_bytes());
        all.push(0);
        all.extend((data.len() as u64).to_le_bytes());
        all.extend(data);
    }
    crate::sha256::hex(&all)
}
