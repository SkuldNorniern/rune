//! The saved shape of a window: its workspaces, their tabs in order, and
//! what was selected.

/// One tab as saved. Only what is needed to bring it back; page state and
/// engine data are not part of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabRecord {
    pub url: String,
    pub title: String,
    pub pinned: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WorkspaceRecord {
    /// Empty for an unnamed workspace; the UI labels it.
    pub name: String,
    /// Whose cookies and storage the workspace's tabs use; `None` private.
    pub profile: Option<super::ProfileId>,
    pub tabs: Vec<TabRecord>,
    /// Index into `tabs`.
    pub selected: Option<usize>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub workspaces: Vec<WorkspaceRecord>,
    /// Index into `workspaces`.
    pub current: usize,
}
