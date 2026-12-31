//! `veree add`, `fetch`, `update`, `remove` and `packages`, with git
//! repositories made in a temporary folder and `file://` addresses.

#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// A temporary folder of this test's own, removed afterwards.
struct Work(PathBuf);

impl Work {
    fn new(name: &str) -> Work {
        let dir = std::env::temp_dir().join(format!("veree-fetch-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("a temporary folder");
        Work(dir.canonicalize().expect("it exists"))
    }

    fn write(&self, rel: &str, text: &str) {
        let path = self.0.join(rel);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, text).expect("written");
    }

    fn read(&self, rel: &str) -> String {
        std::fs::read_to_string(self.0.join(rel)).expect(rel)
    }

    fn url(&self, repo: &str) -> String {
        format!("file://{}", self.0.join(repo).display())
    }

    fn git(&self, repo: &str, args: &[&str]) {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(args)
            .current_dir(self.0.join(repo))
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}: {out:?}");
    }

    /// Commit what is in `repo`, making it first if need be, and tag it.
    fn commit(&self, repo: &str, tag: Option<&str>) {
        if !self.0.join(repo).join(".git").exists() {
            self.git(repo, &["init", "--quiet"]);
        }
        self.git(repo, &["add", "-A"]);
        self.git(repo, &["commit", "--quiet", "--allow-empty", "-m", "c"]);
        if let Some(tag) = tag {
            self.git(repo, &["tag", tag]);
        }
    }

    /// `veree` run in `folder`: its output and error output, and code.
    fn veree(&self, folder: &str, args: &[&str]) -> (String, i32) {
        let out = Command::new(env!("CARGO_BIN_EXE_veree"))
            .args(args)
            .current_dir(self.0.join(folder))
            .env_remove("VEREE_DRIVER")
            .output()
            .expect("veree runs");
        let text = [out.stdout, out.stderr].concat();
        (
            String::from_utf8_lossy(&text).into_owned(),
            out.status.code().unwrap_or(-1),
        )
    }

    fn ok(&self, folder: &str, args: &[&str]) -> String {
        let (text, code) = self.veree(folder, args);
        assert_eq!(code, 0, "veree {args:?}:\n{text}");
        text
    }

    fn refused(&self, folder: &str, args: &[&str], why: &str) {
        let (text, code) = self.veree(folder, args);
        assert!(
            code != 0 && text.contains(why),
            "veree {args:?}: {code}\n{text}"
        );
    }

    /// The folder of the only fetched package called `name` in `app`.
    fn fetched(&self, name: &str) -> PathBuf {
        let all = self.0.join("app/.veree/packages");
        let mine = |p: &Path| {
            let file = p
                .file_name()
                .expect("a name")
                .to_string_lossy()
                .into_owned();
            file.starts_with(&format!("{name}-"))
        };
        std::fs::read_dir(all)
            .expect("packages")
            .map(|e| e.expect("an entry").path())
            .find(|p| mine(p))
            .expect(name)
    }

    /// `base`, and `log` that uses `base` v1.0.0 and prints; and a new
    /// package `app`.
    fn libraries(&self) {
        self.base("1.0.0", 1);
        self.commit("base", Some("v1.0.0"));
        let deps = format!(
            "\n[deps]\nbase = {{ git = \"{}\", tag = \"v1.0.0\" }}\n",
            self.url("base")
        );
        self.write("log/veree.toml", &manifest("log", "1.0.0", &deps));
        self.write(
            "log/out.vr",
            "module log.out\n\nuse base.num\n\npub fn say(x: i64) ! io: print(x + num.more())\n",
        );
        self.commit("log", Some("v1.0.0"));
        self.ok(".", &["new", "app"]);
    }

    fn base(&self, version: &str, more: i64) {
        self.write("base/veree.toml", &manifest("base", version, ""));
        let source = format!(
            "module base.num\n\npub fn more() -> i64:\n    examples: more() == {more}\n    {more}\n"
        );
        self.write("base/num.vr", &source);
    }

    fn use_log(&self) {
        self.write("app/main.vr", "use log.out\n\nfn main(): out.say(41)\n");
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn manifest(name: &str, version: &str, rest: &str) -> String {
    format!("[package]\nname = \"{name}\"\nversion = \"{version}\"\n{rest}")
}

#[test]
fn add_fetch_and_the_lock_file() {
    let w = Work::new("add");
    w.libraries();
    assert_eq!(w.read("app/.gitignore"), ".veree/packages/\n");
    let said = w.ok("app", &["add", "log", &w.url("log")]);
    assert!(
        said.starts_with("added `log` 1.0.0 (tag v1.0.0, commit "),
        "{said}"
    );
    assert!(said.contains("  veree approve log io\n"), "{said}");
    let toml = w.read("app/veree.toml");
    let line = format!("log = {{ git = \"{}\", tag = \"v1.0.0\" }}\n", w.url("log"));
    assert!(toml.ends_with(&line), "{toml}");
    let lock = w.read("app/veree.lock");
    assert!(
        lock.contains("name = \"base\"") && lock.contains("name = \"log\""),
        "{lock}"
    );

    w.use_log();
    w.refused("app", &["run", "main.vr"], "V0145");
    w.ok("app", &["approve", "log", "io"]);
    assert_eq!(w.ok("app", &["run", "main.vr"]), "42\n");
    let list = w.ok("app", &["packages"]);
    assert!(list.contains("log 1.0.0: git "), "{list}");
    assert!(list.contains("effects allowed: io\n"), "{list}");
    assert!(list.contains("used by `log`"), "{list}");

    // The lock file stays the same, and so does what is fetched from it.
    assert_eq!(w.ok("app", &["fetch"]), "everything is here\n");
    assert_eq!(w.read("app/veree.lock"), lock);
    std::fs::remove_dir_all(w.0.join("app/.veree/packages")).expect("removed");
    w.refused("app", &["run", "main.vr"], "V0165");
    // A moved tag changes nothing: the lock file names the commit.
    w.base("1.0.0", 100);
    w.commit("base", None);
    w.git("base", &["tag", "-f", "v1.0.0"]);
    let said = w.ok("app", &["fetch", "--locked"]);
    assert!(said.contains("fetched `base`"), "{said}");
    assert_eq!(w.read("app/veree.lock"), lock);
    assert_eq!(w.ok("app", &["run", "main.vr"]), "42\n");

    // `remove` takes what nothing else needs.
    let old = w.fetched("base");
    assert_eq!(w.ok("app", &["remove", "log"]), "removed `log`\n");
    assert!(!old.exists() && !w.0.join("app/veree.lock").exists());
    assert!(!w.read("app/veree.toml").contains("log"));
}

#[test]
fn a_changed_file_is_refused() {
    let w = Work::new("changed");
    w.libraries();
    w.ok("app", &["add", "log", &w.url("log")]);
    let file = w.fetched("log").join("out.vr");
    let text = std::fs::read_to_string(&file).expect("fetched");
    std::fs::write(&file, format!("{text}\n# changed\n")).expect("written");
    w.refused("app", &["fetch"], "do not match the SHA-256");

    // Nor is a clone that differs from the lock file's hash installed.
    std::fs::remove_dir_all(w.fetched("log")).expect("removed");
    let lock = w.read("app/veree.lock");
    let at = lock.rfind("sha256 = \"").expect("a hash") + 10;
    let mut wrong = lock.clone();
    wrong.replace_range(at..at + 64, &"0".repeat(64));
    w.write("app/veree.lock", &wrong);
    w.refused("app", &["fetch"], "do not match the SHA-256");
    assert_eq!(w.read("app/veree.lock"), wrong);
    w.write("app/veree.lock", "[[package]]\nname = \"../x\"\n");
    w.refused("app", &["fetch"], "veree.lock is not valid (line 2)");
    w.use_log();
    w.refused("app", &["check", "main.vr"], "V0166");
}

#[test]
fn locked_refuses_to_change_the_lock_file() {
    let w = Work::new("locked");
    w.libraries();
    let line = format!("\n[deps]\nbase = {{ git = \"{}\" }}\n", w.url("base"));
    w.write("app/veree.toml", &manifest("app", "0.1.0", &line));
    w.refused("app", &["fetch", "--locked"], "veree.lock would change");
    assert!(!w.0.join("app/veree.lock").exists());
    w.ok("app", &["fetch"]);
    w.ok("app", &["fetch", "--locked"]);
    w.write("app/veree.toml", &manifest("app", "0.1.0", ""));
    w.refused("app", &["fetch", "--locked"], "veree.lock would change");
}

#[test]
fn update_stays_within_the_major_version() {
    let w = Work::new("update");
    w.libraries();
    w.ok("app", &["add", "base", &w.url("base")]);
    assert_eq!(w.ok("app", &["update"]), "everything is up to date\n");
    w.base("1.2.0", 2);
    w.commit("base", Some("v1.2.0"));
    w.base("2.0.0", 3);
    w.commit("base", Some("v2.0.0"));
    let said = w.ok("app", &["update", "base"]);
    assert!(said.starts_with("`base` 1.0.0 ("), "{said}");
    assert!(said.contains(") -> 1.2.0 ("), "{said}");
    assert!(w.read("app/veree.toml").contains("tag = \"v1.2.0\""));

    // Without version tags, the newest commit of the branch.
    w.write("plain/veree.toml", &manifest("plain", "0.1.0", ""));
    w.commit("plain", None);
    w.ok("app", &["add", "plain", &w.url("plain")]);
    w.write("plain/veree.toml", &manifest("plain", "0.2.0", ""));
    w.commit("plain", None);
    assert_eq!(w.ok("app", &["fetch"]), "everything is here\n");
    let said = w.ok("app", &["update", "plain"]);
    assert!(said.contains("-> 0.2.0 ("), "{said}");
    w.refused("app", &["update", "nothing"], "is not a git dependency");
}

#[test]
fn two_commits_of_one_package_are_refused() {
    let w = Work::new("conflict");
    w.libraries();
    w.base("1.1.0", 2);
    w.commit("base", Some("v1.1.0"));
    w.ok("app", &["add", "log", &w.url("log")]);
    let before = (w.read("app/veree.toml"), w.read("app/veree.lock"));
    let url = w.url("base");
    w.refused("app", &["add", "base", &url, "--tag", "v1.1.0"], "V0167");
    w.refused(
        "app",
        &["add", "base", &url, "--tag", "v1.1.0"],
        "`log` asks for tag v1.0.0",
    );
    assert_eq!((w.read("app/veree.toml"), w.read("app/veree.lock")), before);
    // The same commit, asked for by its id, is no conflict.
    let lock = w.read("app/veree.lock");
    let at = lock.find("commit = \"").expect("base comes first") + 10;
    w.ok("app", &["add", "base", &url, "--rev", &lock[at..at + 12]]);
    w.ok("app", &["fetch", "--locked"]);
}

#[test]
fn hostile_sources_are_refused() {
    let w = Work::new("hostile");
    w.ok(".", &["new", "app"]);
    let toml = w.read("app/veree.toml");
    for source in [
        "-upload-pack=id",
        "ext::sh -c id",
        "http://example.com/x",
        "ssh://-oProxyCommand=id/x",
        "git@-oProxyCommand=id:x",
    ] {
        // `--tag` keeps a word that starts with `-` from being a flag.
        w.refused(
            "app",
            &["add", "x", source, "--tag", "v1"],
            "not a git address",
        );
    }
    let url = w.url("x");
    w.refused("app", &["add", "../x", &url], "is not a package name");
    w.refused(
        "app",
        &["add", "x", &url, "--tag", "--all"],
        "is not a tag name",
    );
    w.refused("app", &["add", "x", &url, "--rev", "-1"], "is not a commit");
    let bad = "\n[deps]\nx = { git = \"--upload-pack=id\" }\n";
    w.write("app/veree.toml", &manifest("app", "0.1.0", bad));
    w.refused("app", &["fetch"], "is not a git address");
    w.write("app/veree.toml", &toml);

    w.write("link/veree.toml", &manifest("link", "1.0.0", ""));
    std::os::unix::fs::symlink("/etc/passwd", w.0.join("link/secret.vr")).expect("a link");
    w.commit("link", None);
    w.refused(
        "app",
        &["add", "link", &w.url("link")],
        "secret.vr is a symbolic link",
    );

    let out = "\n[deps]\nsecret = { path = \"../../..\" }\n";
    w.write("leaves/veree.toml", &manifest("leaves", "1.0.0", out));
    w.commit("leaves", None);
    w.refused("app", &["add", "leaves", &w.url("leaves")], "V0168");
    assert_eq!(w.read("app/veree.toml"), toml);
    assert!(!w.0.join("app/veree.lock").exists());
}
