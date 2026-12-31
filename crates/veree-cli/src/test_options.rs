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
    /// `--tag A`: only tests with one of these tags.
    pub tags: Vec<String>,
    /// `--skip-tag A`: no tests with one of these tags.
    pub skip_tags: Vec<String>,
}

impl TestOptions {
    /// Whether the options leave anything out.
    pub(crate) fn chooses(&self) -> bool {
        self.filter.is_some() || !self.tags.is_empty() || !self.skip_tags.is_empty()
    }

    /// Whether the run named `label`, with the tags `tags`, is chosen.
    pub(crate) fn wants(&self, label: &str, tags: &[String]) -> bool {
        let named = self
            .filter
            .as_ref()
            .is_none_or(|t| label.contains(t.as_str()));
        let tagged = self.tags.is_empty() || self.tags.iter().any(|t| tags.contains(t));
        named && tagged && !self.skip_tags.iter().any(|t| tags.contains(t))
    }
}
