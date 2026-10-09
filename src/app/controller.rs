use crate::browser::navigation::{DEFAULT_SEARCH, is_internal, resolve_input};
use crate::browser::session::{Session, TabRecord};
use crate::browser::{LoadState, ProfileId, Tab, TabId, WorkspaceId};
use crate::engine::{Engine, EngineCommand, EngineEvent};

/// How many closed tabs can be reopened.
const RECENTLY_CLOSED: usize = 25;

/// Everything the UI can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    OpenTab {
        input: Option<String>,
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
    Stop(TabId),
    ReopenClosedTab,
    MoveTab {
        tab: TabId,
        index: usize,
    },
    SetPinned {
        tab: TabId,
        pinned: bool,
    },
    /// The page area moved or changed size, in logical pixels.
    ResizeViewport(Viewport),
    /// Browser chrome wants the keyboard: take it from the page.
    ReleaseFocus,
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

/// Read-only view of the browser for drawing.
#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub profile: ProfileId,
    pub workspace: WorkspaceId,
    pub tabs: Vec<TabSnapshot>,
    pub selected: Option<TabId>,
}

impl Snapshot {
    pub fn selected_tab(&self) -> Option<&TabSnapshot> {
        let id = self.selected?;
        self.tabs.iter().find(|t| t.id == id)
    }
}

/// The single owner of browser state. The UI sends [`Command`]s, engines
/// send [`EngineEvent`]s; nothing else changes tabs.
pub struct AppController {
    engine: Box<dyn Engine>,
    profile: ProfileId,
    workspace: WorkspaceId,
    tabs: Vec<Tab>,
    selected: Option<TabId>,
    closed: Vec<String>,
    next_tab: u64,
    next_generation: u64,
    search_template: String,
    viewport: Option<Viewport>,
    /// Bumped on every visible change, so savers know when to save.
    revision: u64,
}

impl AppController {
    /// Starts with one profile, one workspace and one new-tab page.
    pub fn new(engine: Box<dyn Engine>) -> Self {
        Self::restore(engine, Session::default())
    }

    /// Brings back a saved session. Tabs come back unloaded; only the
    /// selected one loads now, the rest when they are selected.
    pub fn restore(engine: Box<dyn Engine>, session: Session) -> Self {
        let mut controller = Self {
            engine,
            profile: crate::browser::DEFAULT_PROFILE,
            workspace: WorkspaceId::new(1),
            tabs: Vec::new(),
            selected: None,
            closed: Vec::new(),
            next_tab: 1,
            next_generation: 1,
            search_template: DEFAULT_SEARCH.to_string(),
            viewport: None,
            revision: 0,
        };
        for record in &session.tabs {
            let id = TabId::new(controller.next_tab);
            controller.next_tab += 1;
            let tab = Tab::restored(id, &record.url, &record.title, record.pinned);
            controller.tabs.push(tab);
        }
        let selected = session
            .selected
            .and_then(|i| controller.tabs.get(i))
            .or(controller.tabs.first())
            .map(Tab::id);
        match selected {
            Some(id) => {
                controller.select(id);
            }
            None => controller.open_tab(None),
        }
        controller
    }

    /// Changes whenever something visible changed.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// The window as it should be saved.
    pub fn session(&self) -> Session {
        Session {
            tabs: self
                .tabs
                .iter()
                .map(|t| TabRecord {
                    url: t.url().to_string(),
                    title: t.title().to_string(),
                    pinned: t.is_pinned(),
                })
                .collect(),
            selected: self
                .selected
                .and_then(|s| self.tabs.iter().position(|t| t.id() == s)),
        }
    }

    pub fn engine_name(&self) -> &'static str {
        self.engine.name()
    }

    pub fn selected(&self) -> Option<TabId> {
        self.selected
    }

    pub fn snapshot(&self) -> Snapshot {
        Snapshot {
            profile: self.profile,
            workspace: self.workspace,
            tabs: self
                .tabs
                .iter()
                .map(|t| TabSnapshot {
                    id: t.id(),
                    url: t.url().to_string(),
                    title: t.title().to_string(),
                    state: t.state().clone(),
                    pinned: t.is_pinned(),
                    can_go_back: t.can_go_back(),
                    can_go_forward: t.can_go_forward(),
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
            Command::Stop(tab) => self.stop(tab),
            Command::ReopenClosedTab => match self.closed.pop() {
                Some(url) => {
                    self.open_tab(Some(url));
                    true
                }
                None => false,
            },
            Command::MoveTab { tab, index } => self.move_tab(tab, index),
            Command::SetPinned { tab, pinned } => match self.tab_mut(tab) {
                Some(t) if t.is_pinned() != pinned => {
                    t.set_pinned(pinned);
                    true
                }
                _ => false,
            },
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
        if let EngineEvent::OpenTabRequested { tab, url } = &event {
            // Only web pages may be opened this way, and only by a live tab.
            let web = url.starts_with("https://") || url.starts_with("http://");
            if !web || self.tab(*tab).is_none() {
                log::debug!(target: "controller", "refused new tab request: {:?}", event);
                return false;
            }
            self.open_tab(Some(url.clone()));
            return true;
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
            EngineEvent::NavigationStarted { .. } => tab.set_state(LoadState::Loading),
            EngineEvent::NavigationCommitted { url, .. } => tab.commit(&url),
            EngineEvent::TitleChanged { title, .. } => tab.set_title(&title),
            EngineEvent::NavigationFinished { .. } => tab.set_state(LoadState::Ready),
            EngineEvent::LoadFailed { message, .. } => tab.set_state(LoadState::Failed(message)),
            EngineEvent::ViewCrashed { .. } => {
                tab.set_state(LoadState::Crashed);
                tab.set_has_view(false);
            }
            EngineEvent::FrameReady { tab: id } => return Some(id) == selected,
            // Window concerns, handled before events reach the controller.
            EngineEvent::OpenTabRequested { .. } | EngineEvent::Shortcut { .. } => return false,
        }
        true
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|t| t.id() == id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.id() == id)
    }

    fn next_generation(&mut self) -> u64 {
        let generation = self.next_generation;
        self.next_generation += 1;
        generation
    }

    fn open_tab(&mut self, url: Option<String>) {
        let id = TabId::new(self.next_tab);
        self.next_tab += 1;
        let index = self
            .selected
            .and_then(|s| self.tabs.iter().position(|t| t.id() == s))
            .map_or(self.tabs.len(), |i| i + 1);
        self.tabs.insert(index, Tab::new(id));
        self.select(id);
        if let Some(url) = url {
            self.navigate(id, &url, true);
        }
    }

    fn close_tab(&mut self, id: TabId) -> bool {
        let Some(index) = self.tabs.iter().position(|t| t.id() == id) else {
            return false;
        };
        let tab = self.tabs.remove(index);
        if tab.has_view() {
            self.engine.handle(EngineCommand::CloseView { tab: id });
        }
        if !tab.is_internal() {
            if self.closed.len() == RECENTLY_CLOSED {
                self.closed.remove(0);
            }
            self.closed.push(tab.url().to_string());
        }
        if self.selected == Some(id) {
            self.selected = None;
            if let Some(next) = self.tabs.get(index.min(self.tabs.len().saturating_sub(1))) {
                let next = next.id();
                self.select(next);
            }
        }
        // A window always has a tab to show.
        if self.tabs.is_empty() {
            self.open_tab(None);
        }
        true
    }

    fn select(&mut self, id: TabId) -> bool {
        if self.selected == Some(id) || self.tab(id).is_none() {
            return false;
        }
        if let Some(old) = self.selected.and_then(|s| self.tab(s))
            && old.has_view()
        {
            let tab = old.id();
            self.engine.handle(EngineCommand::SetVisible {
                tab,
                visible: false,
            });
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
        let generation = self.next_generation();
        let visible = self.selected == Some(id);
        let viewport = self.viewport;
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
            self.engine.handle(EngineCommand::CreateView { tab: id });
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
        self.engine.handle(EngineCommand::Navigate {
            tab: id,
            generation,
            url: url.to_string(),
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

    fn move_tab(&mut self, id: TabId, index: usize) -> bool {
        let Some(from) = self.tabs.iter().position(|t| t.id() == id) else {
            return false;
        };
        let to = index.min(self.tabs.len() - 1);
        if from == to {
            return false;
        }
        let tab = self.tabs.remove(from);
        self.tabs.insert(to, tab);
        true
    }
}

impl Default for AppController {
    fn default() -> Self {
        Self::new(Box::new(crate::engine::fake::FakeEngine::default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::browser::navigation::NEW_TAB_URL;
    use crate::engine::fake::{FakeEngine, FakeLog};

    fn controller() -> (AppController, FakeLog) {
        let (engine, log) = FakeEngine::new();
        (AppController::new(Box::new(engine)), log)
    }

    fn selected(c: &AppController) -> TabId {
        c.selected().expect("a tab is always selected")
    }

    fn generation_of(log: &FakeLog) -> u64 {
        log.take()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                EngineCommand::Navigate { generation, .. } => Some(generation),
                _ => None,
            })
            .expect("a navigate command")
    }

    fn go(c: &mut AppController, input: &str) {
        let tab = selected(c);
        c.dispatch(Command::Navigate {
            tab,
            input: input.to_string(),
        });
    }

    #[test]
    fn starts_with_a_new_tab_page_and_no_engine_work() {
        let (c, log) = controller();
        let snap = c.snapshot();
        assert_eq!(snap.tabs.len(), 1);
        assert_eq!(snap.tabs[0].url, NEW_TAB_URL);
        assert_eq!(snap.tabs[0].state, LoadState::Internal);
        assert!(log.take().is_empty());
    }

    #[test]
    fn first_navigation_creates_the_view_once() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "example.com");
        let commands = log.take();
        assert_eq!(commands[0], EngineCommand::CreateView { tab });
        assert!(matches!(
            commands.last(),
            Some(EngineCommand::Navigate { url, .. }) if url == "https://example.com"
        ));
        go(&mut c, "example.org");
        assert!(!log.take().contains(&EngineCommand::CreateView { tab }));
    }

    #[test]
    fn late_events_from_older_navigations_are_dropped() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "a.com");
        let a = generation_of(&log);
        go(&mut c, "b.com");
        go(&mut c, "c.com");
        let current = generation_of(&log);

        let stale = [
            EngineEvent::NavigationCommitted {
                tab,
                generation: a,
                url: "https://a.com".into(),
            },
            EngineEvent::TitleChanged {
                tab,
                generation: a,
                title: "A".into(),
            },
            EngineEvent::NavigationFinished { tab, generation: a },
        ];
        for event in stale {
            assert!(!c.handle_event(event));
        }
        let snap = c.snapshot();
        assert_eq!(snap.tabs[0].url, "https://c.com");
        assert_eq!(snap.tabs[0].state, LoadState::Loading);

        c.handle_event(EngineEvent::TitleChanged {
            tab,
            generation: current,
            title: "C".into(),
        });
        c.handle_event(EngineEvent::NavigationFinished {
            tab,
            generation: current,
        });
        let snap = c.snapshot();
        assert_eq!(snap.tabs[0].title, "C");
        assert_eq!(snap.tabs[0].state, LoadState::Ready);
    }

    #[test]
    fn events_for_a_closed_tab_are_dropped() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "a.com");
        let generation = generation_of(&log);
        c.dispatch(Command::CloseTab(tab));
        assert!(log.take().contains(&EngineCommand::CloseView { tab }));
        assert!(!c.handle_event(EngineEvent::NavigationFinished { tab, generation }));
        // The window got a fresh tab.
        assert_eq!(c.snapshot().tabs.len(), 1);
        assert_ne!(selected(&c), tab);
    }

    #[test]
    fn stop_makes_the_running_load_stale() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "slow.com");
        let generation = generation_of(&log);
        assert!(c.dispatch(Command::Stop(tab)));
        let stopped = log.take().into_iter().find_map(|c| match c {
            EngineCommand::Stop { tab: t, generation } if t == tab => Some(generation),
            _ => None,
        });
        assert!(stopped.is_some_and(|g| g > generation));
        assert!(!c.handle_event(EngineEvent::LoadFailed {
            tab,
            generation,
            message: "aborted".into(),
        }));
        assert_eq!(c.snapshot().tabs[0].state, LoadState::Ready);
    }

    #[test]
    fn back_and_forward_walk_history() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "a.com");
        go(&mut c, "b.com");
        log.take();
        assert!(c.dispatch(Command::Back(tab)));
        assert_eq!(c.snapshot().tabs[0].url, "https://a.com");
        assert!(c.dispatch(Command::Back(tab)));
        assert_eq!(c.snapshot().tabs[0].url, NEW_TAB_URL);
        assert!(!c.dispatch(Command::Back(tab)));
        assert!(c.dispatch(Command::Forward(tab)));
        assert!(c.dispatch(Command::Forward(tab)));
        assert_eq!(c.snapshot().tabs[0].url, "https://b.com");
        assert!(!c.snapshot().tabs[0].can_go_forward);
        // A new navigation after going back drops the forward entries.
        c.dispatch(Command::Back(tab));
        go(&mut c, "d.com");
        assert!(!c.snapshot().tabs[0].can_go_forward);
    }

    #[test]
    fn redirects_update_the_url() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "a.com");
        let generation = generation_of(&log);
        c.handle_event(EngineEvent::NavigationCommitted {
            tab,
            generation,
            url: "https://www.a.com/".into(),
        });
        assert_eq!(c.snapshot().tabs[0].url, "https://www.a.com/");
    }

    #[test]
    fn switching_tabs_hides_and_shows_views() {
        let (mut c, log) = controller();
        let first = selected(&c);
        go(&mut c, "a.com");
        c.dispatch(Command::OpenTab {
            input: Some("b.com".into()),
        });
        let second = selected(&c);
        log.take();
        c.dispatch(Command::SelectTab(first));
        let commands = log.take();
        assert!(commands.contains(&EngineCommand::SetVisible {
            tab: second,
            visible: false
        }));
        assert!(commands.contains(&EngineCommand::SetVisible {
            tab: first,
            visible: true
        }));
    }

    #[test]
    fn closed_tabs_can_be_reopened() {
        let (mut c, _log) = controller();
        go(&mut c, "a.com");
        c.dispatch(Command::OpenTab { input: None });
        let blank = selected(&c);
        let first = c.snapshot().tabs[0].id;
        c.dispatch(Command::CloseTab(first));
        c.dispatch(Command::CloseTab(blank));
        assert!(c.dispatch(Command::ReopenClosedTab));
        assert_eq!(
            c.snapshot().selected_tab().map(|t| t.url.as_str()),
            Some("https://a.com")
        );
        assert!(
            !c.dispatch(Command::ReopenClosedTab),
            "new-tab pages are not remembered"
        );
    }

    #[test]
    fn new_tabs_open_next_to_the_selected_one() {
        let (mut c, _log) = controller();
        let first = selected(&c);
        c.dispatch(Command::OpenTab { input: None });
        let third_pos = selected(&c);
        c.dispatch(Command::SelectTab(first));
        c.dispatch(Command::OpenTab { input: None });
        let order: Vec<TabId> = c.snapshot().tabs.iter().map(|t| t.id).collect();
        assert_eq!(order[0], first);
        assert_eq!(order[2], third_pos);
    }

    #[test]
    fn pages_can_open_web_tabs_but_nothing_else() {
        let (mut c, _log) = controller();
        let opener = selected(&c);
        let request = |url: &str| EngineEvent::OpenTabRequested {
            tab: opener,
            url: url.to_string(),
        };
        assert!(!c.handle_event(request("rune://newtab")));
        assert!(!c.handle_event(request("javascript:alert(1)")));
        assert!(c.handle_event(request("https://example.com/")));
        assert_eq!(c.snapshot().tabs.len(), 2);
        assert_eq!(
            c.snapshot().selected_tab().map(|t| t.url.as_str()),
            Some("https://example.com/")
        );
    }

    #[test]
    fn new_views_get_the_current_viewport() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        let viewport = Viewport {
            x: 232,
            y: 46,
            width: 800,
            height: 600,
        };
        c.dispatch(Command::ResizeViewport(viewport));
        go(&mut c, "a.com");
        let commands = log.take();
        assert_eq!(commands[0], EngineCommand::CreateView { tab });
        assert_eq!(commands[1], viewport.resize(tab));
    }

    fn saved(urls: &[&str], selected: usize) -> Session {
        Session {
            tabs: urls
                .iter()
                .map(|u| TabRecord {
                    url: u.to_string(),
                    title: format!("title of {u}"),
                    pinned: u.contains("pin"),
                })
                .collect(),
            selected: Some(selected),
        }
    }

    #[test]
    fn restore_loads_only_the_selected_tab() {
        let (engine, log) = FakeEngine::new();
        let session = saved(&["https://a.com", "https://b.com", "https://c.com"], 1);
        let mut c = AppController::restore(Box::new(engine), session);
        let snap = c.snapshot();
        assert_eq!(snap.tabs.len(), 3);
        assert_eq!(snap.tabs[0].state, LoadState::Unloaded);
        assert_eq!(snap.tabs[1].state, LoadState::Loading);
        assert_eq!(snap.tabs[0].title, "title of https://a.com");
        let creates = |cmds: &[EngineCommand]| {
            cmds.iter()
                .filter(|c| matches!(c, EngineCommand::CreateView { .. }))
                .count()
        };
        assert_eq!(creates(&log.take()), 1);

        c.dispatch(Command::SelectTab(snap.tabs[2].id));
        assert_eq!(creates(&log.take()), 1);
        assert_eq!(c.snapshot().tabs[2].state, LoadState::Loading);
    }

    #[test]
    fn session_round_trips_order_pins_and_selection() {
        let session = saved(&["https://pin.com", "rune://newtab", "https://b.com"], 2);
        let c = AppController::restore(Box::new(FakeEngine::default()), session.clone());
        assert_eq!(c.session(), session);
        assert!(c.snapshot().tabs[0].pinned);
        assert_eq!(c.snapshot().tabs[1].state, LoadState::Internal);
    }

    #[test]
    fn empty_session_starts_with_a_new_tab() {
        let c = AppController::restore(Box::new(FakeEngine::default()), Session::default());
        assert_eq!(c.snapshot().tabs.len(), 1);
    }

    #[test]
    fn revision_moves_only_on_visible_change() {
        let (mut c, _log) = controller();
        let start = c.revision();
        let tab = selected(&c);
        c.dispatch(Command::SelectTab(tab));
        assert_eq!(c.revision(), start);
        go(&mut c, "a.com");
        assert!(c.revision() > start);
    }

    #[test]
    fn crashed_view_is_recreated_on_reload() {
        let (mut c, log) = controller();
        let tab = selected(&c);
        go(&mut c, "a.com");
        log.take();
        c.handle_event(EngineEvent::ViewCrashed { tab });
        assert_eq!(c.snapshot().tabs[0].state, LoadState::Crashed);
        c.dispatch(Command::Reload(tab));
        assert!(log.take().contains(&EngineCommand::CreateView { tab }));
    }
}
