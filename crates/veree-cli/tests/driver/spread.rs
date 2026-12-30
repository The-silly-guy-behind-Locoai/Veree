//! Checking many files at once.

use std::path::{Path, PathBuf};

/// `check` on every path, four at a time: it counts what it compared and
/// says what was wrong. Gives the count and what was wrong, in order.
pub fn spread(
    paths: &[PathBuf],
    check: impl Fn(&Path, &mut usize, &mut Vec<String>) + Sync,
) -> (usize, Vec<String>) {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        let (mut count, mut found) = (0, Vec::new());
        loop {
            let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let Some(path) = paths.get(i) else {
                return (count, found);
            };
            let mut wrong = Vec::new();
            check(path, &mut count, &mut wrong);
            found.extend(wrong.into_iter().map(|w| (i, w)));
        }
    };
    let (mut count, mut found) = (0, Vec::new());
    std::thread::scope(|s| {
        // The interpreter recurses deeply: give it the stack `veree` does.
        let workers: Vec<_> = (0..4)
            .map(|_| {
                let worker = std::thread::Builder::new().stack_size(1 << 30);
                worker.spawn_scoped(s, work).expect("the worker starts")
            })
            .collect();
        for w in workers {
            let (n, wrong) = w.join().expect("the check does not panic");
            count += n;
            found.extend(wrong);
        }
    });
    found.sort();
    (count, found.into_iter().map(|(_, w)| w).collect())
}
