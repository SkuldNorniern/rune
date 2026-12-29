mod workspaces;

use std::collections::BTreeMap;

use crate::browser::navigation::{DEFAULT_SEARCH, is_internal, resolve_input};
use crate::browser::session::{Session, TabRecord, WorkspaceRecord};
use crate::browser::{LoadState, ProfileId, Tab, TabId, WorkspaceId};
use crate::engine::{Engine, EngineCommand, EngineEvent, FormPost};

/// How many closed tabs can be reopened.
const RECENTLY_CLOSED: usize = 25;

/// A closed tab's history, so reopening it brings back its place and scrolls.
pub(crate) struct ClosedTab {
    history: Vec<String>,
    position: usize,
    scrolls: Vec<f32>,
}

/// Everything the UI can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    OpenTab {
        input: Option<String>,
    },
    /// A link opened in a new tab that stays in the background; it loads when selected.
    OpenBackgroundTab {
        url: String,
    },
    CloseTab(TabId),
    SelectTab(TabId),
    /// Omnibox input: a URL, a host name or search terms.
    Navigate {
        tab: TabId,
        input: String,
    },
    Back(TabId),
    Forward(TabId),
    Reload(TabId),
    /// The vertical scroll of the selected tab's page, kept for its history entry.
    RememberScroll { tab: TabId, y: f32 },
    /// Reload, first dropping the engine's copy of the page.
    ReloadFresh(TabId),
    Stop(TabId),
    ReopenClosedTab,
    /// Moves a tab within its workspace; `index` counts that workspace's tabs.
    MoveTab {
        tab: TabId,
        index: usize,
    },
    SetPinned {
        tab: TabId,
        pinned: bool,
    },
    /// Opens a new workspace, with the current workspace's profile, a new
    /// tab, and switches to it.
    CreateWorkspace {
        name: String,
    },
    /// Changes whose cookies and storage a workspace browses with. Its open
    /// pages are closed and load again under the new profile; nothing of
    /// the old profile's state carries over.
    SetWorkspaceProfile {
        workspace: WorkspaceId,
        profile: Option<ProfileId>,
    },
    SwitchWorkspace(WorkspaceId),
    RenameWorkspace {
        workspace: WorkspaceId,
        name: String,
    },
    /// Removes a workspace. Its tabs are closed, or kept by moving them to
    /// the neighbouring workspace. The last workspace cannot be removed.
    DeleteWorkspace {
        workspace: WorkspaceId,
        close_tabs: bool,
    },
    /// Moves a tab to another workspace. Within one profile the page stays
    /// loaded; into another profile it loads again there.
    MoveTabToWorkspace {
        tab: TabId,
        workspace: WorkspaceId,
    },
    /// The page area moved or changed size, in logical pixels.
    ResizeViewport(Viewport),
    /// Browser chrome wants the keyboard: take it from the page.
    ReleaseFocus,
    /// The selected page's developer tools, where the engine has them.
    OpenDevTools,
    /// A question or change of the developer tools.
    Inspect { tab: TabId, ask: crate::engine::inspect::InspectAsk },
    /// The user used a form control of the selected page.
    PageControl {
        node: usize,
        action: crate::engine::ControlAction,
    },
    /// The primary button went down on the selected page, in page content coordinates.
    PagePointerDown {
        x: f32,
        y: f32,
        button: u8,
        clicks: u32,
    },
    /// A button came up over the selected page; the page's click fires.
    PagePointerUp {
        x: f32,
        y: f32,
        button: u8,
    },
    /// The secondary button was clicked on the selected page.
    PageContextMenu {
        x: f32,
        y: f32,
    },
    /// The pointer moved over the selected page, in page content coordinates.
    /// Off the page, `x` and `y` are negative.
    PagePointerMove {
        x: f32,
        y: f32,
    },
    /// The modifier keys held for the pointer events that follow.
    PageModifiers {
        modifiers: crate::engine::KeyModifiers,
    },
    /// A wheel turn of `dy` pixels over the selected page at (x, y).
    PageWheel {
        x: f32,
        y: f32,
        dy: f32,
    },
    /// Keyboard scrolling of the selected page by `dy` pixels.
    PageScroll {
        dy: f32,
    },
    /// Choose option `index` of the selected page's open `<select>` popup.
    PageSelectChoose { index: usize },
    /// Whether pages prefer a dark colour scheme, for every tab.
    PagePrefersDark {
        dark: bool,
    },
    /// Zoom factor of the selected page.
    PageZoom {
        factor: f32,
    },
    /// A key pressed or released on the selected page.
    PageKey {
        key: String,
        code: String,
        modifiers: crate::engine::KeyModifiers,
        pressed: bool,
    },
    /// Committed text from outside a key press, typed into the selected page.
    PageText(String),
    /// An IME composition step in the selected page.
    PageComposition(crate::engine::Composition),
}

/// Where the page area is, in logical pixels relative to the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewport {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

impl Viewport {
    fn resize(self, tab: TabId) -> EngineCommand {
        EngineCommand::Resize {
            tab,
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

/// Read-only view of one tab for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct TabSnapshot {
    pub id: TabId,
    pub url: String,
    pub title: String,
    pub state: LoadState,
    pub pinned: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub favicon: Option<crate::browser::Favicon>,
    pub stopped_for_memory: bool,
}

impl TabSnapshot {
    /// The title, or the URL while there is none.
    pub fn label(&self) -> &str {
        if self.title.is_empty() {
            &self.url
        } else {
            &self.title
        }
    }
}

/// Read-only view of one workspace for drawing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkspaceSnapshot {
    pub id: WorkspaceId,
    pub profile: Option<ProfileId>,
    /// Empty when unnamed.
    pub name: String,
    pub tab_count: usize,
}

/// Read-only view of the browser for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    /// The current workspace's profile; `None` is private.
    pub profile: Option<ProfileId>,
    pub workspaces: Vec<WorkspaceSnapshot>,
    pub workspace: WorkspaceId,
    /// The current workspace's tabs, in order.
    pub tabs: Vec<TabSnapshot>,
    pub selected: Option<TabId>,
}

impl Snapshot {
    pub fn selected_tab(&self) -> Option<&TabSnapshot> {
        let id = self.selected?;
        self.tabs.iter().find(|t| t.id == id)
    }
}

struct Workspace {
    id: WorkspaceId,
    name: String,
    profile: Option<ProfileId>,
    /// The tab to show when this workspace is switched to.
    selected: Option<TabId>,
}

/// The single owner of browser state. The UI sends [`Command`]s, engines
/// send [`EngineEvent`]s; nothing else changes tabs.
pub struct AppController {
    engine: Box<dyn Engine>,
    /// For workspaces made with no profile of their own: the default
    /// profile, or `None` in a private window.
    default_profile: Option<ProfileId>,
    workspaces: Vec<Workspace>,
    current: WorkspaceId,
    /// Every tab of every workspace, each workspace's in its order.
    tabs: Vec<Tab>,
    /// The current workspace's selected tab.
    selected: Option<TabId>,
    closed: Vec<ClosedTab>,
    /// The zoom each site keeps, in percent, by host; a site without one is at 100.
    site_zooms: BTreeMap<String, u32>,
    next_tab: u64,
    next_workspace: u64,
    next_generation: u64,
    search_template: String,
    viewport: Option<Viewport>,
    /// Bumped on every visible change, so savers know when to save.
    revision: u64,
}

impl AppController {
    /// Starts with one workspace on the default profile and a new-tab page.
    pub fn new(engine: Box<dyn Engine>) -> Self {
        Self::restore(
            engine,
            Session::default(),
            Some(crate::browser::DEFAULT_PROFILE),
        )
    }

    /// Brings back a saved session. Tabs come back unloaded; only the
    /// current workspace's selected tab loads now, the rest when selected.
    /// `default_profile` is for workspaces with none: `None` makes a
    /// private window, whose workspaces are all private.
    pub fn restore(
        engine: Box<dyn Engine>,
        session: Session,
        default_profile: Option<ProfileId>,
    ) -> Self {
        let mut controller = Self {
            engine,
            default_profile,
            workspaces: Vec::new(),
            current: WorkspaceId::new(0),
            tabs: Vec::new(),
            selected: None,
            closed: Vec::new(),
            site_zooms: BTreeMap::new(),
            next_tab: 1,
            next_workspace: 1,
            next_generation: 1,
            search_template: DEFAULT_SEARCH.to_string(),
            viewport: None,
            revision: 0,
        };
        for record in &session.workspaces {
            // A private window keeps everything private, whatever was saved.
            let profile = default_profile.and(record.profile);
            let workspace = controller.add_workspace(&record.name, profile);
            let first = controller.tabs.len();
            for tab in &record.tabs {
                let id = controller.next_tab_id();
                controller.tabs.push(Tab::restored(
                    id, workspace, &tab.url, &tab.title, tab.pinned,
                ));
            }
            let selected = record
                .selected
                .and_then(|i| controller.tabs.get(first + i))
                .or(controller.tabs.get(first))
                .filter(|t| t.workspace() == workspace)
                .map(Tab::id);
            if let Some(ws) = controller.workspace_mut(workspace) {
                ws.selected = selected;
            }
        }
        if controller.workspaces.is_empty() {
            controller.add_workspace("", default_profile);
        }
        let current = session
            .workspaces
            .get(session.current)
            .and(controller.workspaces.get(session.current))
            .or(controller.workspaces.first())
            .map(|w| w.id);
        if let Some(current) = current {
            controller.enter_workspace(current);
        }
        controller
    }

    /// Changes whenever something visible changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The window as it should be saved.
    pub fn session(&self) -> Session {
        let workspaces = self
            .workspaces
            .iter()
            .map(|ws| {
                let tabs: Vec<&Tab> = self.tabs_in(ws.id).collect();
                let selected = if ws.id == self.current {
                    self.selected
                } else {
                    ws.selected
                };
                WorkspaceRecord {
                    name: ws.name.clone(),
                    profile: ws.profile,
                    selected: selected.and_then(|s| tabs.iter().position(|t| t.id() == s)),
                    tabs: tabs
                        .iter()
                        .map(|t| TabRecord {
                            url: t.url().to_string(),
                            title: t.title().to_string(),
                            pinned: t.is_pinned(),
                        })
                        .collect(),
                }
            })
            .collect();
        Session {
            workspaces,
            current: self.workspace_index(self.current).unwrap_or(0),
        }
    }

    /// Closes every view and drops the engine, for a window going away.
    pub fn detach_engine(&mut self) {
        let views: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|t| t.has_view())
            .map(Tab::id)
            .collect();
        for tab in views {
            self.engine.handle(EngineCommand::CloseView { tab });
            if let Some(t) = self.tab_mut(tab) {
                t.set_has_view(false);
            }
        }
        self.engine = Box::new(crate::engine::fake::FakeEngine::default());
    }

    pub fn capabilities(&self) -> crate::engine::EngineCapabilities {
        self.engine.capabilities()
    }

    pub fn engine_name(&self) -> &'static str {
        self.engine.name()
    }

    pub fn selected(&self) -> Option<TabId> {
        self.selected
    }

    /// The profile a tab's workspace uses (`None` is private) and the tab's URL.
    pub fn tab_site(&self, tab: TabId) -> Option<(Option<ProfileId>, String, String)> {
        let tab = self.tabs.iter().find(|t| t.id() == tab)?;
        let profile = self.workspaces.iter().find(|w| w.id == tab.workspace())?.profile;
        Some((profile, tab.url().to_string(), tab.title().to_string()))
    }

    /// The zoom each site keeps, in percent, by host.
    pub fn site_zooms(&self) -> &BTreeMap<String, u32> {
        &self.site_zooms
    }

    /// Replaces the per-site zoom, as loaded from storage at start.
    pub fn set_site_zooms(&mut self, zooms: BTreeMap<String, u32>) {
        self.site_zooms = zooms;
    }

    fn site_zoom(&self, url: &str) -> Option<u32> {
        site_host(url).and_then(|host| self.site_zooms.get(&host).copied())
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            profile: self.current_profile(),
            workspaces: self
                .workspaces
                .iter()
                .map(|ws| WorkspaceSnapshot {
                    id: ws.id,
                    profile: ws.profile,
                    name: ws.name.clone(),
                    tab_count: self.tabs_in(ws.id).count(),
                })
                .collect(),
            workspace: self.current,
            tabs: self
                .tabs_in(self.current)
                .map(|t| TabSnapshot {
                    id: t.id(),
                    url: t.url().to_string(),
                    title: t.title().to_string(),
                    state: t.state().clone(),
                    pinned: t.is_pinned(),
                    can_go_back: t.can_go_back(),
                    can_go_forward: t.can_go_forward(),
                    favicon: t.favicon().cloned(),
                    stopped_for_memory: t.stopped_for_memory(),
                })
                .collect(),
            selected: self.selected,
        }
    }

    /// Applies a UI command. Returns whether anything visible changed.
    pub fn dispatch(&mut self, command: Command) -> bool {
        let changed = self.apply(command);
        self.revision += u64::from(changed);
        changed
    }

    fn apply(&mut self, command: Command) -> bool {
        match command {
            Command::OpenTab { input } => {
                let url = input.and_then(|i| resolve_input(&i, &self.search_template));
                self.open_tab(url);
                true
            }
            Command::OpenBackgroundTab { url } => {
                self.open_background_tab(url);
                true
            }
            Command::CloseTab(tab) => self.close_tab(tab),
            Command::SelectTab(tab) => self.select(tab),
            Command::Navigate { tab, input } => {
                match resolve_input(&input, &self.search_template) {
                    Some(url) => self.navigate(tab, &url, true),
                    None => false,
                }
            }
            Command::Back(tab) => self.step(tab, false),
            Command::Forward(tab) => self.step(tab, true),
            Command::Reload(tab) => match self.tab(tab).map(|t| t.url().to_string()) {
                Some(url) => self.navigate(tab, &url, false),
                None => false,
            },
            Command::RememberScroll { tab, y } => {
                if let Some(t) = self.tab_mut(tab).filter(|t| !t.is_loading()) {
                    t.remember_scroll(y);
                }
                false
            }
            Command::ReloadFresh(tab) => match self.tab(tab).map(|t| t.url().to_string()) {
                Some(url) => {
                    self.engine.handle(EngineCommand::ForgetCached { tab, url: url.clone() });
                    self.navigate(tab, &url, false)
                }
                None => false,
            },
            Command::Stop(tab) => self.stop(tab),
            Command::ReopenClosedTab => match self.closed.pop() {
                Some(closed) => {
                    let url = closed.history.get(closed.position).cloned();
                    self.open_tab(None);
                    if let (Some(id), Some(url)) = (self.selected, url) {
                        if let Some(tab) = self.tab_mut(id) {
                            tab.restore_history(closed.history, closed.position, closed.scrolls);
                        }
                        self.navigate(id, &url, false);
                    }
                    true
                }
                None => false,
            },
            Command::MoveTab { tab, index } => self.move_tab(tab, index),
            Command::SetPinned { tab, pinned } => self.set_pinned(tab, pinned),
            Command::CreateWorkspace { name } => {
                self.create_workspace(&name);
                true
            }
            Command::SwitchWorkspace(workspace) => self.switch_workspace(workspace),
            Command::SetWorkspaceProfile { workspace, profile } => {
                self.set_workspace_profile(workspace, profile)
            }
            Command::RenameWorkspace { workspace, name } => self.rename_workspace(workspace, name),
            Command::DeleteWorkspace {
                workspace,
                close_tabs,
            } => self.delete_workspace(workspace, close_tabs),
            Command::MoveTabToWorkspace { tab, workspace } => {
                self.move_tab_to_workspace(tab, workspace)
            }
            Command::Inspect { tab, ask } => {
                if self.tab(tab).is_some_and(Tab::has_view) {
                    self.engine.handle(EngineCommand::Inspect { tab, ask });
                }
                false
            }
            Command::OpenDevTools => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::OpenDevTools { tab });
                }
                false
            }
            Command::PageControl { node, action } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageControl { tab, node, action });
                }
                false
            }
            Command::PageContextMenu { x, y } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageContextMenu { tab, x, y });
                }
                false
            }
            Command::PagePointerDown { x, y, button, clicks } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PagePointerDown { tab, x, y, button, clicks });
                }
                false
            }
            Command::PagePointerUp { x, y, button } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PagePointerUp { tab, x, y, button });
                }
                false
            }
            Command::PagePointerMove { x, y } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PagePointerMove { tab, x, y });
                }
                false
            }
            Command::PageModifiers { modifiers } => {
                if let Some(tab) = self.selected {
                    self.engine.handle(EngineCommand::PageModifiers { tab, modifiers });
                }
                false
            }
            Command::PageWheel { x, y, dy } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageWheel { tab, x, y, dy });
                }
                false
            }
            Command::PageSelectChoose { index } => {
                if let Some(tab) = self.selected {
                    self.engine.handle(EngineCommand::PageSelectChoose { tab, index });
                }
                false
            }
            Command::PagePrefersDark { dark } => {
                self.engine.handle(EngineCommand::PagePrefersDark { dark });
                true
            }
            Command::PageZoom { factor } => {
                if let Some(tab) = self.selected {
                    self.engine.handle(EngineCommand::PageZoom { tab, factor });
                    let url = self.tab(tab).map(|t| t.url().to_string()).unwrap_or_default();
                    if let Some(host) = site_host(&url) {
                        let percent = (factor * 100.0).round() as u32;
                        if percent == 100 {
                            self.site_zooms.remove(&host);
                        } else {
                            self.site_zooms.insert(host, percent);
                        }
                    }
                }
                true
            }
            Command::PageScroll { dy } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageScroll { tab, dy });
                }
                false
            }
            Command::PageKey { key, code, modifiers, pressed } => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageKey { tab, key, code, modifiers, pressed });
                }
                false
            }
            Command::PageText(text) => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageText { tab, text });
                }
                false
            }
            Command::PageComposition(composition) => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::PageComposition { tab, composition });
                }
                false
            }
            Command::ReleaseFocus => {
                if let Some(tab) = self
                    .selected
                    .filter(|s| self.tab(*s).is_some_and(Tab::has_view))
                {
                    self.engine.handle(EngineCommand::ReleaseFocus { tab });
                }
                false
            }
            Command::ResizeViewport(viewport) => {
                self.viewport = Some(viewport);
                let views: Vec<TabId> = self
                    .tabs
                    .iter()
                    .filter(|t| t.has_view())
                    .map(Tab::id)
                    .collect();
                for tab in views {
                    self.engine.handle(viewport.resize(tab));
                }
                false
            }
        }
    }

    /// Applies an engine event. Events for closed tabs or superseded
    /// navigations are dropped. Returns whether anything visible changed.
    pub fn handle_event(&mut self, event: EngineEvent) -> bool {
        let changed = self.apply_event(event);
        self.revision += u64::from(changed);
        changed
    }

    fn apply_event(&mut self, event: EngineEvent) -> bool {
        if let EngineEvent::OpenTabRequested { tab, url, background } = &event {
            // Only web pages may be opened this way, and only by a live tab.
            let web = url.starts_with("https://") || url.starts_with("http://");
            if !web || self.tab(*tab).is_none() {
                log::debug!(target: "controller", "refused new tab request: {:?}", event);
                return false;
            }
            let opened = if *background {
                self.open_background_tab(url.clone())
            } else {
                self.open_tab(Some(url.clone()));
                self.selected
            };
            if let Some(id) = opened {
                self.set_opener(id, *tab);
            }
            return true;
        }
        // Script-driven navigation, checked against the tab's current page.
        match &event {
            EngineEvent::PageNavigation { tab, generation, url, replace } => {
                let current = self.tab(*tab).is_some_and(|t| t.generation() == *generation);
                let web = url.starts_with("https://") || url.starts_with("http://");
                return current && web && self.navigate(*tab, url, !replace);
            }
            EngineEvent::FormSubmitted { tab, generation, url, post, new_tab } => {
                let current = self.tab(*tab).is_some_and(|t| t.generation() == *generation);
                let web = url.starts_with("https://") || url.starts_with("http://");
                if !current || !web {
                    return false;
                }
                let mut to = *tab;
                if *new_tab {
                    self.open_tab(None);
                    let Some(opened) = self.selected else { return false };
                    self.set_opener(opened, *tab);
                    to = opened;
                }
                return self.send(to, url, Some(post.clone()), true);
            }
            EngineEvent::HistoryStep { tab, generation, delta } => {
                if !self.tab(*tab).is_some_and(|t| t.generation() == *generation) {
                    return false;
                }
                return match self.tab_mut(*tab).and_then(|t| t.step_by(*delta)) {
                    Some(url) => self.navigate(*tab, &url, false),
                    None => false,
                };
            }
            _ => {}
        }
        let selected = self.selected;
        let Some(tab) = self.tab_mut(event.tab()) else {
            log::debug!(target: "controller", "dropped event for closed tab: {:?}", event);
            return false;
        };
        if let Some(generation) = event.generation()
            && generation != tab.generation()
        {
            log::debug!(target: "controller", "dropped stale event: {:?}", event);
            return false;
        }
        match event {
            EngineEvent::NavigationStarted { .. } => {
                tab.set_stopped_for_memory(false);
                tab.set_state(LoadState::Loading)
            }
            EngineEvent::MemoryStopped { .. } => tab.set_stopped_for_memory(true),
            EngineEvent::NavigationCommitted { url, .. } => tab.commit(&url),
            EngineEvent::TitleChanged { title, .. } => tab.set_title(&title),
            EngineEvent::NavigationFinished { .. } => {
                tab.set_state(LoadState::Ready);
                // Back, forward and reload return to where the page was left.
                let saved = tab.saved_scroll();
                if saved > 0.0 {
                    self.engine.handle(EngineCommand::PageScroll { tab: event.tab(), dy: saved });
                }
            }
            EngineEvent::LoadFailed { message, .. } => tab.set_state(LoadState::Failed(message)),
            EngineEvent::FaviconChanged { icon, .. } => tab.set_favicon(icon),
            EngineEvent::ViewCrashed { .. } => {
                tab.set_state(LoadState::Crashed);
                tab.set_has_view(false);
            }
            EngineEvent::FrameReady { tab: id } => return Some(id) == selected,
            EngineEvent::PageUrlChanged { url, replace, .. } => tab.change_url(&url, replace),
            EngineEvent::PageNavigation { .. } | EngineEvent::FormSubmitted { .. } | EngineEvent::HistoryStep { .. } => return false,
            // Window concerns, handled before events reach the controller.
            EngineEvent::OpenTabRequested { .. }
            | EngineEvent::ContextMenu { .. }
            | EngineEvent::MiddlePressed { .. }
            | EngineEvent::PageCopied { .. }
            | EngineEvent::PasteRequested { .. }
            | EngineEvent::SelectPopup { .. }
            | EngineEvent::Shortcut { .. }
            | EngineEvent::Console { .. }
            | EngineEvent::Inspected { .. }
            | EngineEvent::DownloadStarted { .. }
            | EngineEvent::DownloadFinished { .. } => return false,
        }
        true
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id() == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id() == id)
    }

    fn tabs_in(&self, workspace: WorkspaceId) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().filter(move |t| t.workspace() == workspace)
    }

    fn next_tab_id(&mut self) -> TabId {
        let id = TabId::new(self.next_tab);
        self.next_tab += 1;
        id
    }

    fn next_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation += 1;
        generation
    }

    fn hide(&mut self, tab: TabId) {
        if self.tab(tab).is_some_and(Tab::has_view) {
            self.engine.handle(EngineCommand::SetVisible {
                tab,
                visible: false,
            });
        }
    }

    /// Opens a tab in the current workspace, after the selected one.
    /// The position right after the selected tab, or at the end of the workspace.
    fn tab_insert_index(&self) -> usize {
        let after = self
            .selected
            .and_then(|s| self.tabs.iter().position(|t| t.id() == s))
            .or_else(|| {
                self.tabs
                    .iter()
                    .rposition(|t| t.workspace() == self.current)
            });
        after.map_or(self.tabs.len(), |i| i + 1)
    }

    fn open_tab(&mut self, url: Option<String>) {
        let id = self.next_tab_id();
        let index = self.tab_insert_index();
        self.tabs.insert(index, Tab::new(id, self.current));
        self.select(id);
        if let Some(url) = url {
            self.navigate(id, &url, true);
        }
    }

    /// Adds a tab after the selected one without selecting it. It stays
    /// unloaded until the user selects it.
    fn open_background_tab(&mut self, url: String) -> Option<TabId> {
        let id = self.next_tab_id();
        let index = self.tab_insert_index();
        self.tabs.insert(index, Tab::restored(id, self.current, &url, "", false));
        Some(id)
    }

    fn set_opener(&mut self, id: TabId, opener: TabId) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id() == id) {
            tab.set_opener(opener);
        }
    }

    /// Takes a tab out of the tab list, closing its view. Selection and an
    /// emptied workspace are the caller's to sort out.
    fn remove_tab(&mut self, id: TabId) -> Option<Tab> {
        let index = self.tabs.iter().position(|t| t.id() == id)?;
        let tab = self.tabs.remove(index);
        if tab.has_view() {
            self.engine.handle(EngineCommand::CloseView { tab: id });
        }
        if !tab.is_internal() {
            if self.closed.len() == RECENTLY_CLOSED {
                self.closed.remove(0);
            }
            let (history, position, scrolls) = tab.history_state();
            self.closed.push(ClosedTab { history, position, scrolls });
        }
        Some(tab)
    }

    /// The tab next to `id` in its workspace, preferring the one after.
    fn neighbour(&self, id: TabId) -> Option<TabId> {
        let workspace = self.tab(id)?.workspace();
        let ids: Vec<TabId> = self.tabs_in(workspace).map(Tab::id).collect();
        let at = ids.iter().position(|t| *t == id)?;
        ids.get(at + 1)
            .or_else(|| at.checked_sub(1).and_then(|i| ids.get(i)))
            .copied()
    }

    fn close_tab(&mut self, id: TabId) -> bool {
        let Some(workspace) = self.tab(id).map(Tab::workspace) else {
            return false;
        };
        // The tab that opened this one comes back first, if it is still open here.
        let opener = self
            .tab(id)
            .and_then(Tab::opener)
            .filter(|o| self.tab(*o).is_some_and(|t| t.workspace() == workspace));
        let next = opener.or_else(|| self.neighbour(id));
        if self.selected == Some(id) {
            self.selected = None;
        }
        if let Some(ws) = self.workspace_mut(workspace)
            && ws.selected == Some(id)
        {
            ws.selected = next;
        }
        self.remove_tab(id);
        if workspace == self.current {
            match next {
                Some(next) if self.selected.is_none() => {
                    self.select(next);
                }
                // A window always has a tab to show.
                None => self.open_tab(None),
                _ => {}
            }
        }
        true
    }

    /// Selects a tab of the current workspace.
    fn select(&mut self, id: TabId) -> bool {
        if self.selected == Some(id) || self.tab(id).is_none_or(|t| t.workspace() != self.current) {
            return false;
        }
        if let Some(old) = self.selected {
            self.hide(old);
        }
        self.selected = Some(id);
        let unloaded = self
            .tab(id)
            .filter(|t| *t.state() == LoadState::Unloaded)
            .map(|t| t.url().to_string());
        if let Some(url) = unloaded {
            self.navigate(id, &url, false);
        } else if self.tab(id).is_some_and(Tab::has_view) {
            self.engine.handle(EngineCommand::SetVisible {
                tab: id,
                visible: true,
            });
        }
        true
    }

    fn navigate(&mut self, id: TabId, url: &str, record: bool) -> bool {
        self.send(id, url, None, record)
    }

    /// Loads `url` in a tab, sending the form `post` there when there is one.
    fn send(&mut self, id: TabId, url: &str, post: Option<FormPost>, record: bool) -> bool {
        let generation = self.next_generation();
        let visible = self.selected == Some(id);
        let viewport = self.viewport;
        let profile = self.tab(id).and_then(|t| self.profile_of(t.workspace()));
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        tab.begin(url, generation, record);
        if is_internal(url) {
            if tab.has_view() {
                self.engine.handle(EngineCommand::SetVisible {
                    tab: id,
                    visible: false,
                });
            }
            return true;
        }
        if !tab.has_view() {
            tab.set_has_view(true);
            self.engine
                .handle(EngineCommand::CreateView { tab: id, profile });
            if let Some(viewport) = viewport {
                self.engine.handle(viewport.resize(id));
            }
        }
        if visible {
            self.engine.handle(EngineCommand::SetVisible {
                tab: id,
                visible: true,
            });
        }
        // The site's own zoom applies to the page it loads; a site without one starts at 100.
        let zoom = self.site_zoom(url).map_or(1.0, |percent| percent as f32 / 100.0);
        self.engine.handle(EngineCommand::PageZoom { tab: id, factor: zoom });
        self.engine.handle(EngineCommand::Navigate {
            tab: id,
            generation,
            url: url.to_string(),
            post,
        });
        true
    }

    fn step(&mut self, id: TabId, forward: bool) -> bool {
        match self.tab_mut(id).and_then(|t| t.step(forward)) {
            Some(url) => self.navigate(id, &url, false),
            None => false,
        }
    }

    fn stop(&mut self, id: TabId) -> bool {
        let generation = self.next_generation();
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        if !tab.is_loading() {
            return false;
        }
        tab.invalidate(generation);
        tab.set_state(LoadState::Ready);
        self.engine.handle(EngineCommand::Stop {
            tab: id,
            generation,
        });
        true
    }

    /// Moves `id` to position `index` among its workspace's tabs.
    fn move_tab(&mut self, id: TabId, index: usize) -> bool {
        let Some(workspace) = self.tab(id).map(Tab::workspace) else {
            return false;
        };
        let ids: Vec<TabId> = self.tabs_in(workspace).map(Tab::id).collect();
        let Some(from) = ids.iter().position(|t| *t == id) else {
            return false;
        };
        let to = index.min(ids.len() - 1);
        if from == to {
            return false;
        }
        let Some(at) = self.tabs.iter().position(|t| t.id() == id) else {
            return false;
        };
        let tab = self.tabs.remove(at);
        let target = ids[to];
        let Some(target_at) = self.tabs.iter().position(|t| t.id() == target) else {
            self.tabs.insert(at, tab);
            return false;
        };
        let insert_at = if to > from { target_at + 1 } else { target_at };
        self.tabs.insert(insert_at, tab);
        true
    }

    /// Pinned tabs lead their workspace's list.
    fn set_pinned(&mut self, id: TabId, pinned: bool) -> bool {
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        if tab.is_pinned() == pinned {
            return false;
        }
        tab.set_pinned(true);
        let workspace = tab.workspace();
        // Counted as pinned for now, `id` goes last in the pinned group:
        // after the others when pinning, before the unpinned when not.
        let pinned_count = self.tabs_in(workspace).filter(|t| t.is_pinned()).count();
        self.move_tab(id, pinned_count - 1);
        if let Some(tab) = self.tab_mut(id) {
            tab.set_pinned(pinned);
        }
        true
    }
}

impl Default for AppController {
    fn default() -> Self {
        Self::new(Box::new(crate::engine::fake::FakeEngine::default()))
    }
}

/// The host a page's zoom is kept under: the host of its URL, lowercased.
fn site_host(url: &str) -> Option<String> {
    let (_, rest) = url.split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests;
