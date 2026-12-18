//! Proof levels.

/// A module's proof level (`@level`), lowest first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Contracts, bounds and overflow are checked at runtime only.
    Sketch,
    /// The default: as `sketch`, plus the formatting and `_` rules.
    #[default]
    Checked,
    /// Every runtime check must be proved, and proved checks are left out.
    Proved,
}

impl Level {
    pub fn as_str(self) -> &'static str {
        match self {
            Level::Sketch => "sketch",
            Level::Checked => "checked",
            Level::Proved => "proved",
        }
    }

    pub fn parse(word: &str) -> Option<Level> {
        [Level::Sketch, Level::Checked, Level::Proved]
            .into_iter()
            .find(|l| l.as_str() == word)
    }
}
