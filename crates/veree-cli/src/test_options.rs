//! What `veree test` was asked to run: the options that choose tests.

/// The options of `veree test`.
#[derive(Debug, Default, Clone)]
pub struct TestOptions {
    /// `-k TEXT`: only names that contain it.
    pub filter: Option<String>,
    /// `--list`: print the names and run nothing.
    pub list: bool,
    /// `--slowest N`: also list the N runs that took the most steps.
    pub slowest: Option<usize>,
}

impl TestOptions {
    /// Whether the options leave anything out.
    pub(crate) fn chooses(&self) -> bool {
        self.filter.is_some()
    }

    /// Whether the run named `label` is chosen.
    pub(crate) fn wants(&self, label: &str) -> bool {
        match &self.filter {
            Some(text) => label.contains(text.as_str()),
            None => true,
        }
    }
}
