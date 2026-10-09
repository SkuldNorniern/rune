use super::navigation::{NEW_TAB_URL, is_internal};
use super::{TabId, WorkspaceId};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadState {
    /// Showing a page Rune draws itself; no engine involved.
    Internal,
    Loading,
    Ready,
    Failed(String),
    /// The engine view died. The tab stays and can be reloaded.
    Crashed,
    /// Restored from a saved session and not loaded yet. Loads when selected.
    Unloaded,
}

/// A page. Only the controller changes it.
#[derive(Clone, Debug)]
pub struct Tab {
    id: TabId,
    workspace: WorkspaceId,
    url: String,
    title: String,
    state: LoadState,
    pinned: bool,
    /// The navigation engine events must belong to; older ones are stale.
    generation: u64,
    /// Whether the engine has a view for this tab.
    has_view: bool,
    history: Vec<String>,
    position: usize,
}

impl Tab {
    pub(crate) fn new(id: TabId, workspace: WorkspaceId) -> Self {
        Self {
            id,
            workspace,
            url: NEW_TAB_URL.to_string(),
            title: String::new(),
            state: LoadState::Internal,
            pinned: false,
            generation: 0,
            has_view: false,
            history: vec![NEW_TAB_URL.to_string()],
            position: 0,
        }
    }

    /// A tab from a saved session: its page is remembered but not loaded.
    pub(crate) fn restored(
        id: TabId,
        workspace: WorkspaceId,
        url: &str,
        title: &str,
        pinned: bool,
    ) -> Self {
        let state = if is_internal(url) {
            LoadState::Internal
        } else {
            LoadState::Unloaded
        };
        Self {
            id,
            workspace,
            url: url.to_string(),
            title: title.to_string(),
            state,
            pinned,
            generation: 0,
            has_view: false,
            history: vec![url.to_string()],
            position: 0,
        }
    }

    pub fn id(&self) -> TabId {
        self.id
    }

    pub fn workspace(&self) -> WorkspaceId {
        self.workspace
    }

    pub(crate) fn set_workspace(&mut self, workspace: WorkspaceId) {
        self.workspace = workspace;
    }

    pub fn url(&self) -> &str {
        &self.url
    }

    pub fn title(&self) -> &str {
        &self.title
    }

    pub fn state(&self) -> &LoadState {
        &self.state
    }

    pub fn is_pinned(&self) -> bool {
        self.pinned
    }

    pub fn is_loading(&self) -> bool {
        self.state == LoadState::Loading
    }

    pub fn is_internal(&self) -> bool {
        is_internal(&self.url)
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn has_view(&self) -> bool {
        self.has_view
    }

    pub fn can_go_back(&self) -> bool {
        self.position > 0
    }

    pub fn can_go_forward(&self) -> bool {
        self.position + 1 < self.history.len()
    }

    pub(crate) fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
    }

    pub(crate) fn set_has_view(&mut self, has_view: bool) {
        self.has_view = has_view;
    }

    /// Starts navigating to `url` under `generation`. `record` adds a
    /// history entry; back, forward and reload move within it instead.
    pub(crate) fn begin(&mut self, url: &str, generation: u64, record: bool) {
        if record {
            self.history.truncate(self.position + 1);
            self.history.push(url.to_string());
            self.position = self.history.len() - 1;
        }
        self.url = url.to_string();
        self.generation = generation;
        if is_internal(url) {
            self.title.clear();
            self.state = LoadState::Internal;
        } else {
            self.state = LoadState::Loading;
        }
    }

    /// Steps through history and returns the URL to load.
    pub(crate) fn step(&mut self, forward: bool) -> Option<String> {
        if forward && self.can_go_forward() {
            self.position += 1;
        } else if !forward && self.can_go_back() {
            self.position -= 1;
        } else {
            return None;
        }
        self.history.get(self.position).cloned()
    }

    /// The engine landed somewhere, possibly after a redirect.
    pub(crate) fn commit(&mut self, url: &str) {
        self.url = url.to_string();
        if let Some(entry) = self.history.get_mut(self.position) {
            *entry = url.to_string();
        }
    }

    pub(crate) fn set_title(&mut self, title: &str) {
        self.title = title.to_string();
    }

    /// Drops what the page had: the engine view and its history. The URL
    /// stays and loads again, under whatever profile the tab now has.
    pub(crate) fn unload(&mut self, generation: u64) {
        self.has_view = false;
        self.generation = generation;
        self.history = vec![self.url.clone()];
        self.position = 0;
        if !is_internal(&self.url) {
            self.state = LoadState::Unloaded;
        }
    }

    pub(crate) fn set_state(&mut self, state: LoadState) {
        self.state = state;
    }

    /// Makes every outstanding engine event for this tab stale.
    pub(crate) fn invalidate(&mut self, generation: u64) {
        self.generation = generation;
    }
}
