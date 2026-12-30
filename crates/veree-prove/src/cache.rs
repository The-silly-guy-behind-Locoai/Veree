//! The proof cache: Z3's answers, kept by what Z3 had been told when it
//! gave them.
//!
//! A key is a digest of every command of one part of the conversation (a
//! part starts with `(reset)`; the prover starts one for each function),
//! up to and including the question, together with Z3's version and the
//! resource limit. Z3 answers the same text the same way, so an answer
//! taken from the cache is exactly the answer it would give: a proof run
//! that uses the cache reports what a run without it reports. Each answer
//! is a small file under the cache folder, written whole before it is
//! named, so runs at the same time can share the folder.

use std::path::PathBuf;

/// Where answers are kept: `$VEREE_PROOF_CACHE`, else `proofs` in
/// `$VEREE_CACHE`, `$XDG_CACHE_HOME/veree` or `~/.cache/veree`. None when
/// `VEREE_PROOF_CACHE` is `off` or no folder is known.
pub fn folder() -> Option<PathBuf> {
    let var = |name: &str| std::env::var(name).ok().filter(|v| !v.is_empty());
    if let Some(v) = var("VEREE_PROOF_CACHE") {
        return (v != "off").then(|| PathBuf::from(v));
    }
    let root = var("VEREE_CACHE")
        .map(PathBuf::from)
        .or_else(|| var("XDG_CACHE_HOME").map(|x| PathBuf::from(x).join("veree")))
        .or_else(|| var("HOME").map(|h| PathBuf::from(h).join(".cache").join("veree")))?;
    Some(root.join("proofs"))
}

pub struct Cache {
    dir: PathBuf,
    /// How many answers were written in this run, to name temporary files.
    written: usize,
}

impl Cache {
    pub fn new(dir: PathBuf) -> Cache {
        Cache { dir, written: 0 }
    }

    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(&key[..2]).join(&key[2..])
    }

    pub fn get(&self, key: &str) -> Option<String> {
        std::fs::read_to_string(self.path(key)).ok()
    }

    /// Keep `answer`. A cache that cannot be written is only slower.
    pub fn put(&mut self, key: &str, answer: &str) {
        let path = self.path(key);
        let Some(parent) = path.parent() else {
            return;
        };
        if std::fs::create_dir_all(parent).is_err() {
            return;
        }
        self.written += 1;
        let tmp = parent.join(format!(
            ".{}-{}-{}",
            &key[2..],
            std::process::id(),
            self.written
        ));
        if std::fs::write(&tmp, answer).is_ok() && std::fs::rename(&tmp, &path).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// A 128-bit digest of text: four FNV-1a hashes of 32 bits with different
/// starting values. Not for security; for naming answers. The prover in
/// Veree computes the same digest.
#[derive(Clone)]
pub struct Digest([u32; 4]);

const PRIME: u32 = 16_777_619;
const BASIS: u32 = 2_166_136_261;

impl Digest {
    pub fn new() -> Digest {
        Digest([BASIS, BASIS ^ 1, BASIS ^ 2, BASIS ^ 3])
    }

    pub fn add(&mut self, text: &str) {
        for b in text.bytes().chain(std::iter::once(b'\n')) {
            for lane in &mut self.0 {
                *lane = (*lane ^ u32::from(b)).wrapping_mul(PRIME);
            }
        }
    }

    pub fn hex(&self) -> String {
        self.0.iter().map(|l| format!("{l:08x}")).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_differ_by_text() {
        let mut a = Digest::new();
        a.add("(check-sat)");
        let mut b = Digest::new();
        b.add("(check-sat) ");
        assert_ne!(a.hex(), b.hex());
        assert_eq!(a.hex().len(), 32);
    }

    #[test]
    fn answers_come_back() {
        let dir = std::env::temp_dir().join(format!("veree-cache-test-{}", std::process::id()));
        let mut c = Cache::new(dir.clone());
        let key = Digest::new().hex();
        assert_eq!(c.get(&key), None);
        c.put(&key, "unsat");
        assert_eq!(c.get(&key).as_deref(), Some("unsat"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
