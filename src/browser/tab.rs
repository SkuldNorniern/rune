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

/// A site's small icon: straight RGBA, row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Favicon {
    pub width: u32,
    pub height: u32,
    pub rgba: std::sync::Arc<[u8]>,
}

impl Favicon {
    /// The largest side accepted from an engine.
    pub const MAX: u32 = 64;

    /// `None` unless `rgba` holds exactly `width` x `height` pixels.
    pub fn new(width: u32, height: u32, rgba: Vec<u8>) -> Option<Self> {
        let fits = (1..=Self::MAX).contains(&width) && (1..=Self::MAX).contains(&height);
        (fits && rgba.len() == (width * height * 4) as usize).then(|| Self {
            width,
            height,
            rgba: rgba.into(),
        })
    }
}

impl Favicon {
    /// Whether most visible pixels are dark, so a dark theme puts a light plate behind the icon.
    /// Mean brightness of the visible pixels, 0 (black) to 1 (white).
    pub fn brightness(&self) -> Option<f64> {
        let (mut sum, mut count) = (0.0f64, 0u32);
        for px in self.rgba.chunks_exact(4) {
            if px[3] < 128 {
                continue;
            }
            let luma = 0.2126 * f64::from(px[0]) + 0.7152 * f64::from(px[1]) + 0.0722 * f64::from(px[2]);
            sum += luma / 255.0;
            count += 1;
        }
        (count > 0).then(|| sum / f64::from(count))
    }

    /// Mostly dark pixels: a light theme leaves them alone, a dark theme plates them.
    pub fn is_dark(&self) -> bool {
        self.brightness().is_some_and(|b| b < 0.22)
    }

    /// Mostly white pixels: a light theme plates them.
    pub fn is_light(&self) -> bool {
        self.brightness().is_some_and(|b| b > 0.8)
    }
}

/// `scheme://host[:port]` of a URL; pages there share an icon.
pub fn origin(url: &str) -> &str {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url;
    };
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    &url[..scheme.len() + 3 + end]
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
    /// The vertical scroll each history entry's page was left at, beside `history`.
    scrolls: Vec<f32>,
    position: usize,
    /// The site's icon, once the engine reported one.
    favicon: Option<Favicon>,
    /// The page's scripts were stopped for memory; cleared by the next navigation.
    stopped_for_memory: bool,
    /// The tab that opened this one from a page, while that tab is open.
    opener: Option<TabId>,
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
            scrolls: vec![0.0],
            position: 0,
            favicon: None,
            stopped_for_memory: false,
            opener: None,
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
            scrolls: vec![0.0],
            position: 0,
            favicon: None,
            stopped_for_memory: false,
            opener: None,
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

    pub fn favicon(&self) -> Option<&Favicon> {
        self.favicon.as_ref()
    }

    pub(crate) fn set_favicon(&mut self, favicon: Favicon) {
        self.favicon = Some(favicon);
    }

    pub(crate) fn set_pinned(&mut self, pinned: bool) {
        self.pinned = pinned;
    }

    pub fn opener(&self) -> Option<TabId> {
        self.opener
    }

    pub(crate) fn set_opener(&mut self, opener: TabId) {
        self.opener = Some(opener);
    }

    pub fn stopped_for_memory(&self) -> bool {
        self.stopped_for_memory
    }

    pub(crate) fn set_stopped_for_memory(&mut self, stopped: bool) {
        self.stopped_for_memory = stopped;
    }

    pub(crate) fn set_has_view(&mut self, has_view: bool) {
        self.has_view = has_view;
    }

    /// Starts navigating to `url` under `generation`. `record` adds a
    /// history entry; back, forward and reload move within it instead.
    pub(crate) fn begin(&mut self, url: &str, generation: u64, record: bool) {
        if record {
            self.push_entry(url);
        }
        self.url = url.to_string();
        self.generation = generation;
        if is_internal(url) {
            self.title.clear();
            self.favicon = None;
            self.state = LoadState::Internal;
        } else {
            self.state = LoadState::Loading;
        }
    }

    /// Adds a history entry for `url` after the current one, dropping the entries ahead of it.
    fn push_entry(&mut self, url: &str) {
        self.history.truncate(self.position + 1);
        self.scrolls.truncate(self.position + 1);
        self.history.push(url.to_string());
        self.scrolls.push(0.0);
        self.position = self.history.len() - 1;
    }

    /// Keeps the vertical scroll the current entry's page was left at.
    pub(crate) fn remember_scroll(&mut self, y: f32) {
        if let Some(scroll) = self.scrolls.get_mut(self.position) {
            *scroll = y.max(0.0);
        }
    }

    /// The history, the current entry and each entry's scroll, to keep for a reopened tab.
    pub fn history_state(&self) -> (Vec<String>, usize, Vec<f32>) {
        (self.history.clone(), self.position, self.scrolls.clone())
    }

    /// Puts back a history kept by [`Tab::history_state`]; the tab then loads its current entry.
    pub(crate) fn restore_history(&mut self, history: Vec<String>, position: usize, scrolls: Vec<f32>) {
        if history.is_empty() {
            return;
        }
        self.position = position.min(history.len() - 1);
        self.scrolls = if scrolls.len() == history.len() { scrolls } else { vec![0.0; history.len()] };
        self.history = history;
    }

    /// The scroll the current entry's page was left at; 0 when it was never scrolled.
    pub fn saved_scroll(&self) -> f32 {
        self.scrolls.get(self.position).copied().unwrap_or(0.0)
    }

    /// The page moved to `url` without loading: a new history entry, or
    /// with `replace` the current one rewritten.
    pub(crate) fn change_url(&mut self, url: &str, replace: bool) {
        if !replace {
            self.push_entry(url);
        }
        self.commit(url);
    }

    /// Moves `delta` entries through history, if there are that many, and
    /// returns the URL to load.
    pub(crate) fn step_by(&mut self, delta: i32) -> Option<String> {
        let target = self.position as i64 + i64::from(delta);
        if delta == 0 || target < 0 || target >= self.history.len() as i64 {
            return None;
        }
        self.position = target as usize;
        self.history.get(self.position).cloned()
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
        // Another site's icon would be wrong; the same site's stays until
        // the page sends its own.
        if origin(url) != origin(&self.url) {
            self.favicon = None;
        }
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
        self.scrolls = vec![0.0];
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

#[cfg(test)]
mod tests {
    use super::*;

    fn icon() -> Favicon {
        Favicon::new(1, 1, vec![0, 0, 0, 255]).expect("icon")
    }

    #[test]
    fn an_icon_stays_within_its_site() {
        let mut tab = Tab::new(TabId::new(1), WorkspaceId::new(1));
        tab.begin("https://a.test/", 1, true);
        tab.commit("https://a.test/");
        tab.set_favicon(icon());
        tab.commit("https://a.test/next?q=1");
        assert!(tab.favicon().is_some());
        tab.commit("https://b.test/");
        assert!(tab.favicon().is_none());
    }

    #[test]
    fn icons_must_match_their_size() {
        assert!(Favicon::new(2, 2, vec![0; 16]).is_some());
        assert!(Favicon::new(2, 2, vec![0; 15]).is_none());
        assert!(Favicon::new(Favicon::MAX + 1, 1, vec![0; 260]).is_none());
        assert_eq!(origin("https://a.test:8080/x#y"), "https://a.test:8080");
    }
}
