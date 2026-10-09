//! The saved shape of a window: which tabs, in what order, which selected.

/// One tab as saved. Only what is needed to bring it back; page state and
/// engine data are not part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabRecord {
    pub url: String,
    pub title: String,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub tabs: Vec<TabRecord>,
    /// Index into `tabs`.
    pub selected: Option<usize>,
}
