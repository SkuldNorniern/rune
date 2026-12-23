//! The browser window. Everything is drawn on one Aurea canvas from
//! controller snapshots; input becomes controller commands.

mod app;
mod dock;
mod dock_view;
mod draw;
mod find;
mod icons;
mod images;
mod lang;
mod menu;
mod line;
mod motion;
mod settings;
#[cfg(test)]
mod shots;
mod suggest;
#[cfg(feature = "celeris")]
mod page;
mod text_input;
mod view;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use aurea::render::DrawingContext;
use aurea::{AureaResult, KeyCode, MouseButton, Window, WindowEvent};

use crate::app::{AppController, Command, Snapshot, Viewport};
use crate::browser::downloads::{DownloadState, Downloads};
use crate::browser::shortcuts::{self, Key, Mods, Shortcut};
use crate::browser::{LoadState, TabId, WorkspaceId};
use crate::engine::{EngineEvent, EventQueue};
use crate::storage::SessionWriter;
use crate::storage::icons::IconStore;
use crate::storage::history::HistoryStore;
use suggest::{Pick, Row};
use crate::storage::settings::{Edge, LanguageChoice, ThemeChoice};
use crate::storage::registry::Registry;
pub use app::{App, EngineFactory, EngineHost, EngineSetup, Request, WindowKind};
use draw::{Area, Theme};
use lang::{Lang, Text};
use menu::{DownloadAction, MenuAction};
use text_input::{Edit, TextInput};
use view::Hit;

/// What a rename field renames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameTarget {
    Workspace(WorkspaceId),
    Profile(crate::browser::ProfileId),
}

pub struct Rename {
    target: RenameTarget,
    input: TextInput,
}

const WHEEL_STEP: f32 = 48.0;
/// Console messages kept per tab.
const CONSOLE_LINES: usize = 500;

/// Window state: the controller plus what only the UI cares about.
/// A `<select>` popup open over the page: the tab it belongs to and the letters typed so far.
struct SelectPopup {
    typed: String,
    /// When the letters in `typed` were last typed.
    typed_at: Option<std::time::Instant>,
}

/// Type-to-find starts over after this long without a letter.
const TYPE_TO_FIND_RESET: std::time::Duration = std::time::Duration::from_millis(1000);

impl SelectPopup {
    /// Adds typed `text` to the find buffer, starting over when the last letter is old.
    fn push_typed(&mut self, text: &str, now: std::time::Instant) {
        if self.typed_at.is_some_and(|last| now.duration_since(last) > TYPE_TO_FIND_RESET) {
            self.typed.clear();
        }
        self.typed.push_str(text);
        self.typed_at = Some(now);
    }
}

pub struct Shell {
    controller: AppController,
    events: EventQueue,
    #[cfg(feature = "celeris")]
    surfaces: Option<crate::engine::celeris::Surfaces>,
    /// The page pictures of the open site's cards, by tab.
    #[cfg(feature = "celeris")]
    thumbs: HashMap<TabId, dock_view::Thumb>,
    kind: WindowKind,
    registry: Rc<RefCell<Registry>>,
    lang: Lang,
    /// The address being typed, while `editing`.
    omnibox: TextInput,
    editing: bool,
    /// A name being typed in place, when renaming.
    rename: Option<Rename>,
    /// Whether the press that is down began on the page, so its release goes there too.
    page_press: Option<u8>,
    /// Where a right click on the page asked for a menu, until the page answers.
    pending_menu_at: Option<(f32, f32)>,
    /// The find bar over the page, while open.
    find: Option<find::Find>,
    /// Whether the page has the keyboard: its keys, text and IME go to the engine.
    page_focus: bool,
    /// Whether an IME composition is open in the page.
    page_composing: bool,
    /// The key text the page got from a key press, which its text event then repeats.
    page_key_text: Option<String>,
    /// Where the omnibox caret was last drawn, for the input method.
    ime_area: Option<aurea::render::Rect>,
    /// An open context menu.
    menu: Option<menu::Menu>,
    /// The page's open `<select>` popup, when the menu is one.
    select: Option<SelectPopup>,
    /// Asks for the application, carried out once the event is handled.
    requests: Vec<Request>,
    /// Whether the window is fullscreen, as the window last reported it.
    fullscreen: bool,
    /// Whether the console panel under the page is showing.
    console_open: bool,
    /// Eased values for hover, menus and loading.
    anim: motion::Motion<view::Anim>,
    /// The tab list as last drawn: id and title, to notice tabs added or closed.
    known_tabs: Option<Vec<(TabId, String)>>,
    /// Rows of closed tabs, fading out where they were: a key, the row, and the title.
    ghosts: Vec<(u64, usize, String)>,
    next_ghost: u64,
    /// The pointer shape the window should show.
    cursor: aurea::CursorIcon,
    /// Page script messages per tab, newest last.
    console: HashMap<TabId, Vec<(String, String)>>,
    /// How far the console's lines are scrolled up from the newest, in pixels.
    console_scroll: f32,
    /// The tab whose memory notice the user closed; it shows again after the next stop.
    notice_dismissed: Option<TabId>,
    /// What this window's pages downloaded.
    downloads: Downloads,
    images: images::Images,
    hits: view::Hits,
    mouse: (f32, f32),
    size: (f32, f32),
    page: Area,
    /// Whether the pointer was last reported over the page.
    page_hover: bool,
    viewport_sent: Option<Viewport>,
    /// The colours the user picked, or the system's.
    /// Whether the system is in dark mode, as last reported.
    system_dark: bool,
    /// The colour scheme last told to the pages.
    page_dark: bool,
    /// Whether the system asks for less motion: rings stop turning.
    reduced_motion: bool,
    /// How far the tab list is scrolled down, in pixels.
    tab_scroll: f32,
    /// How far the dock's site cells are scrolled, in pixels.
    site_scroll: f32,
    /// How far the open site's page cards are scrolled.
    page_scroll: f32,
    /// How far the settings card's body is scrolled, in pixels.
    settings_scroll: f32,
    /// Whether the dock is hidden after the page scrolls down.
    dock_hidden: bool,
    /// The site whose pages are open in the dock, by host.
    open_site: Option<String>,
    /// The selected tab the list was last scrolled to show.
    revealed: Option<TabId>,
    writer: Option<SessionWriter>,
    saved_revision: Option<u64>,
    /// Site icons seen by this window; normal windows keep them on disk.
    icons: IconStore,
    /// The icon button the pointer rests on, and since when: its tooltip waits a moment.
    tip: Option<(Hit, std::time::Instant)>,
    /// Set by an event that changed only a hover: the area to repaint, instead of the window.
    damage: Option<Area>,
    /// The sidebar edge is being dragged to a new width.
    resizing: bool,
    /// A press on the sidebar edge: the edge resizes once the pointer moves `DRAG_START` pixels.
    edge_press: Option<(f32, f32)>,
    /// The control keyboard focus is on, if any.
    focus: Option<Hit>,
    /// A tab pressed with the pointer: a drag reorders it once the pointer moves.
    tab_press: Option<TabPress>,
    /// A press on a dock site, until it is a click or a drag to another site.
    site_press: Option<SitePress>,
    /// A press on the top band, where the pointer drags the window once it moves `DRAG_START` pixels.
    window_press: Option<(f32, f32)>,
    /// Whether an error page shows its technical detail.
    details_open: bool,
    /// The settings card is open over the window.
    settings_open: bool,
    /// The chrome button a left press started on; it fires on release.
    button_press: Option<Hit>,
    /// The native window, for moving, maximising and closing it. Tests have none.
    window: Option<std::rc::Rc<aurea::Window>>,
    /// Remembered pages, for omnibox suggestions and the new tab page.
    history: HistoryStore,
    /// The suggestion the keyboard is on, if any.
    suggest_highlight: Option<usize>,
    /// Set by Escape: the suggestions stay closed until the text changes.
    suggest_hidden: bool,
}

impl Shell {
    fn drain_events(&mut self) -> bool {
        let mut changed = false;
        while let Some(event) = self.events.try_recv() {
            changed |= match event {
                EngineEvent::Shortcut { shortcut, .. } => self.perform(shortcut),
                EngineEvent::Console {
                    tab,
                    level,
                    message,
                } => {
                    let lines = self.console.entry(tab).or_default();
                    if lines.len() == CONSOLE_LINES {
                        lines.remove(0);
                    }
                    lines.push((level, message));
                    self.console_open
                }
                EngineEvent::DownloadStarted { url, path, .. } => {
                    self.downloads.started(url, path);
                    true
                }
                EngineEvent::DownloadFinished {
                    url, path, success, ..
                } => {
                    self.downloads.finished(url, path, success);
                    true
                }
                EngineEvent::FrameReady { tab } => {
                    // The page's scroll is kept for its history entry, so going back returns to it.
                    let y = self.scroll_of(tab);
                    self.controller.dispatch(Command::RememberScroll { tab, y });
                    self.controller.handle_event(event)
                }
                EngineEvent::PageCopied { text, .. } => {
                    let _ = aurea::window::clipboard::set_text(&text);
                    false
                }
                EngineEvent::SelectPopup { tab, options, selected, rect, .. } => {
                    self.open_select_popup(tab, options, selected, rect)
                }
                EngineEvent::PasteRequested { .. } => match aurea::window::clipboard::text().ok().flatten() {
                    Some(text) => self.command(Command::PageText(text)),
                    None => false,
                },
                EngineEvent::ContextMenu { tab, prevented, link, selection, field } => {
                    self.context_menu_answer(tab, prevented, link, selection, field)
                }
                EngineEvent::MiddlePressed { tab, x, y, prevented } => {
                    self.middle_pressed(tab, x, y, prevented)
                }
                EngineEvent::FaviconChanged { tab, ref icon, .. } => {
                    if let Some((profile, url, _)) = self.controller.tab_site(tab) {
                        self.icons.put(profile, &url, icon.clone());
                    }
                    self.controller.handle_event(event)
                }
                EngineEvent::NavigationFinished { tab, .. } => {
                    let changed = self.controller.handle_event(event);
                    if let Some((profile, url, title)) = self.controller.tab_site(tab) {
                        self.history.record(profile, &url, &title);
                    }
                    changed
                }
                event => self.controller.handle_event(event),
            };
        }
        changed
    }

    /// Hands the session to the writer when it changed since last time.
    fn persist(&mut self) {
        let revision = self.controller.revision();
        if self.saved_revision == Some(revision) {
            return;
        }
        if let Some(writer) = &self.writer {
            writer.save(self.controller.session());
        }
        self.saved_revision = Some(revision);
    }

    /// Saves what is left, waits for the write and lets go of the engine.
    /// On window close.
    fn shut_down(&mut self) {
        self.persist();
        if let Some(writer) = &mut self.writer {
            writer.finish();
        }
        self.controller.detach_engine();
    }

    /// What the current workspace's profile is called in the sidebar.
    fn profile_label(&self) -> String {
        if self.kind == WindowKind::EngineTest {
            return self.lang.text(Text::CelerisTest).to_string();
        }
        let profile = self.controller.snapshot().profile;
        App::profile_label(self.lang, &self.registry.borrow(), profile)
    }

    /// What the current workspace is called in the sidebar and the rail.
    fn workspace_name(&self, snapshot: &crate::app::Snapshot) -> String {
        snapshot
            .workspaces
            .iter()
            .position(|w| w.id == snapshot.workspace)
            .map(|i| view::workspace_label(self, &snapshot.workspaces[i], i))
            .unwrap_or_default()
    }

    /// Workspaces (switch, new, rename, close), then profiles and windows.
    fn open_profile_menu(&mut self) -> bool {
        let snapshot = self.controller.snapshot();
        let workspace = snapshot.workspace;
        let mut items = Vec::new();
        for (i, ws) in snapshot.workspaces.iter().enumerate() {
            let mark = if ws.id == workspace { "✓ " } else { "" };
            let name = view::workspace_label(self, ws, i);
            items.push((format!("{mark}{name}"), MenuAction::Command(Command::SwitchWorkspace(ws.id))));
        }
        items.push((
            self.lang.text(Text::TipNewWorkspace).to_string(),
            MenuAction::Command(Command::CreateWorkspace { name: String::new() }),
        ));
        items.push((
            self.lang.text(Text::RenameWorkspace).to_string(),
            MenuAction::Rename(RenameTarget::Workspace(workspace)),
        ));
        // The last workspace stays: closing it is not offered.
        if snapshot.workspaces.len() > 1 {
            items.extend([
                (
                    self.lang.text(Text::CloseWorkspaceKeepTabs).to_string(),
                    MenuAction::Command(Command::DeleteWorkspace { workspace, close_tabs: false }),
                ),
                (
                    self.lang.text(Text::CloseWorkspaceAndTabs).to_string(),
                    MenuAction::Command(Command::DeleteWorkspace { workspace, close_tabs: true }),
                ),
            ]);
        }
        items.push(("".to_string(), MenuAction::Separator));
        if self.kind == WindowKind::Normal {
            let registry = self.registry.borrow();
            for profile in registry.profiles() {
                let mark = if snapshot.profile == Some(profile.id) {
                    "✓ "
                } else {
                    ""
                };
                let name = App::profile_label(self.lang, &registry, Some(profile.id));
                let command = Command::SetWorkspaceProfile {
                    workspace,
                    profile: Some(profile.id),
                };
                items.push((format!("{mark}{name}"), MenuAction::Command(command)));
            }
            drop(registry);
            items.push((
                self.lang.text(Text::NewProfile).to_string(),
                MenuAction::NewProfile,
            ));
            if let Some(profile) = snapshot.profile {
                items.push((
                    self.lang.text(Text::RenameProfile).to_string(),
                    MenuAction::Rename(RenameTarget::Profile(profile)),
                ));
            }
        }
        items.push((
            self.lang.text(Text::NewPrivateWindow).to_string(),
            MenuAction::Window(Request::NewPrivateWindow),
        ));
        // Last: a tool for working on Rune's own engine, in debug builds only.
        #[cfg(feature = "celeris")]
        if cfg!(debug_assertions) {
            items.push((
                self.lang.text(Text::CelerisTestWindow).to_string(),
                MenuAction::Window(Request::NewCelerisWindow),
            ));
        }
        self.menu = menu::Menu::new(self.mouse, items);
        self.anim.set(view::Anim::Menu, 0.0);
        true
    }

    /// Makes a profile and gives it to the current workspace.
    fn new_profile_for_workspace(&mut self) {
        let mut registry = self.registry.borrow_mut();
        let number = registry.profiles().len() + 1;
        let name = self
            .lang
            .text(Text::ProfileNumber)
            .replace("{}", &number.to_string());
        let profile = registry.create(&name);
        drop(registry);
        let workspace = self.controller.snapshot().workspace;
        self.command(Command::SetWorkspaceProfile {
            workspace,
            profile: Some(profile),
        });
    }

    fn command(&mut self, command: Command) -> bool {
        let before = self.selected();
        let changed = self.controller.dispatch(command);
        // A popup belongs to the tab it opened on: switching tabs closes it.
        if self.selected() != before {
            self.close_popups();
        }
        changed
    }

    /// Closes the context menu and any `<select>` popup.
    fn close_popups(&mut self) {
        self.menu = None;
        self.select = None;
    }

    /// The area a hover change from `before` to `after` repaints: both controls' areas.
    /// `None` (repaint all) while a tooltip shows, or when a control has no area.
    fn hover_damage(&self, before: Option<Hit>, after: Option<Hit>) -> Option<Area> {
        if self.tip.is_some() {
            return None;
        }
        let snapshot = self.controller.snapshot();
        let sb = self.sidebar_w();
        let area = |hit: Option<Hit>| -> Option<Option<Area>> {
            match hit {
                None => Some(None),
                Some(h) => view::focus_area(h, &snapshot, self.size, self.shown_now(), sb, self.tab_scroll, self.downloads.items(), 0).map(Some),
            }
        };
        match (area(before)?, area(after)?) {
            (Some(a), Some(b)) => Some(a.union(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }

    /// Takes the area a hover-only event asked to repaint, if it did.
    pub(super) fn take_damage(&mut self) -> Option<Area> {
        self.damage.take()
    }

    fn selected(&self) -> Option<TabId> {
        self.controller.selected()
    }

    /// Tells the engine the page size when it changes.
    fn sync_viewport(&mut self, page: Area) {
        self.page = page;
        let viewport = Viewport {
            x: page.x as i32,
            y: page.y as i32,
            width: page.w.max(1.0) as u32,
            height: page.h.max(1.0) as u32,
        };
        if self.viewport_sent != Some(viewport) {
            self.viewport_sent = Some(viewport);
            self.command(Command::ResizeViewport(viewport));
        }
    }

    /// The resolved URL of the link under the pointer, on a page Rune
    /// draws itself.
    fn link_under_pointer(&self) -> Option<String> {
        if !self.on_page(self.mouse) {
            return None;
        }
        #[cfg(feature = "celeris")]
        {
            let snapshot = self.controller.snapshot();
            let tab = snapshot.selected_tab()?;
            let frame = self.surfaces.as_ref()?.frame(tab.id)?;
            let scroll = self.scroll_of(tab.id);
            let point = (
                self.mouse.0 - self.page.x,
                self.mouse.1 - self.page.y + scroll,
            );
            let href = page::link_at(&frame, point)?;
            crate::browser::navigation::resolve_link(&tab.url, href)
        }
        #[cfg(not(feature = "celeris"))]
        None
    }

    /// The form control under the pointer, in the selected page.
    fn control_under_pointer(&self) -> Option<(TabId, page::Control)> {
        if !self.on_page(self.mouse) {
            return None;
        }
        #[cfg(feature = "celeris")]
        {
            let snapshot = self.controller.snapshot();
            let tab = snapshot.selected_tab()?;
            let frame = self.surfaces.as_ref()?.frame(tab.id)?;
            let scroll = self.scroll_of(tab.id);
            let point = (self.mouse.0 - self.page.x, self.mouse.1 - self.page.y + scroll);
            page::control_at(&frame, point).map(|control| (tab.id, control))
        }
        #[cfg(not(feature = "celeris"))]
        None
    }

    /// Clicking a form control other than a text field: the page clicks it.
    fn use_control(&mut self, control: page::Control) -> bool {
        self.page_focus = true;
        self.command(Command::PageControl { node: control.node, action: crate::engine::ControlAction::Activate });
        true
    }

    /// Ends an open IME composition, for when the page loses the keyboard.
    fn end_page_composition(&mut self) {
        if self.page_composing {
            self.page_composing = false;
            self.command(Command::PageComposition(crate::engine::Composition::End(String::new())));
        }
    }

    /// Keys, text and IME composition while the page has the keyboard. Browser
    /// shortcuts and Escape are left to the window: `None` lets them fall through.
    fn page_event(&mut self, event: &WindowEvent) -> Option<bool> {
        match event {
            WindowEvent::KeyInput { key, pressed, modifiers } => {
                if *key == KeyCode::Escape || (*pressed && is_browser_shortcut(*key, modifiers)) {
                    return None;
                }
                let (dom_key, code, printable) = page_key(*key, modifiers.shift)?;
                let typing = printable && !modifiers.ctrl && !modifiers.meta;
                self.page_key_text = (*pressed && typing).then(|| dom_key.clone());
                let modifiers = crate::engine::KeyModifiers {
                    alt: modifiers.alt,
                    ctrl: modifiers.ctrl,
                    meta: modifiers.meta,
                    shift: modifiers.shift,
                };
                self.command(Command::PageKey { key: dom_key, code, modifiers, pressed: *pressed });
                Some(false)
            }
            WindowEvent::TextInput { text } => {
                if self.page_composing {
                    self.page_composing = false;
                    self.command(Command::PageComposition(crate::engine::Composition::End(text.clone())));
                    return Some(false);
                }
                if self.page_key_text.take().as_deref() == Some(text.as_str()) {
                    // The key press already typed this character.
                    return Some(false);
                }
                self.command(Command::PageText(text.clone()));
                Some(false)
            }
            WindowEvent::ImePreedit { text, .. } => {
                if text.is_empty() {
                    self.end_page_composition();
                    return Some(false);
                }
                if !self.page_composing {
                    self.page_composing = true;
                    self.command(Command::PageComposition(crate::engine::Composition::Start));
                }
                self.command(Command::PageComposition(crate::engine::Composition::Update(text.clone())));
                Some(false)
            }
            _ => None,
        }
    }

    /// The selected page's vertical scroll offset, as the engine reports it.
    fn scroll_of(&self, tab: TabId) -> f32 {
        #[cfg(feature = "celeris")]
        if let Some(scroll) = self.surfaces.as_ref().and_then(|s| s.scroll(tab)) {
            return scroll;
        }
        let _ = tab;
        0.0
    }

    /// The pointer in page content coordinates (the scroll offset included), if a tab is selected.
    fn page_point(&self) -> Option<(f32, f32)> {
        self.page_point_at(self.mouse)
    }

    /// Whether `at` is on the page itself: inside the page area and not on the dock's
    /// chrome or an open site's panel, which float over the page in a floating layout.
    fn on_page(&self, at: (f32, f32)) -> bool {
        self.page.contains(at) && !self.chrome_over(at)
    }

    /// Whether `at` is on the dock's strips or an open site's panel.
    fn chrome_over(&self, at: (f32, f32)) -> bool {
        if let Some((frame, _)) = dock::controls(self.size) {
            if frame.sites.contains(at) || frame.bar.contains(at) || (frame.caption.w > 0.0 && frame.caption.contains(at)) {
                return true;
            }
        }
        let l = view::layout(self.size, self.shown_now(), self.sidebar_w());
        if [l.notice, l.console].into_iter().flatten().any(|card| card.contains(at)) {
            return true;
        }
        let panel = self.page_panel().map(|(panel, _)| panel);
        if self.find.is_some() && view::find_area(l.room, panel).contains(at) {
            return true;
        }
        self.page_panel().is_some_and(|(panel, _)| panel.contains(at))
    }

    /// Whether `at` is empty bar space: a press there can drag the window and a double click
    /// there maximises it, and a click focuses the address.
    fn bar_background(&self, at: (f32, f32)) -> bool {
        match dock::controls(self.size) {
            Some((frame, _)) => frame.bar.contains(at) && self.hits.at(at).is_none(),
            None => false,
        }
    }

    /// Whether a press at `at` with no control under it drags the window.
    fn drag_region(&self, at: (f32, f32)) -> bool {
        if dock::controls(self.size).is_some() {
            return self.bar_background(at);
        }
        at.1 < view::TOOLBAR
    }

    /// `at` in page content coordinates (scroll included), if a tab is selected.
    fn page_point_at(&self, at: (f32, f32)) -> Option<(f32, f32)> {
        let tab = self.selected()?;
        Some((at.0 - self.page.x, at.1 - self.page.y + self.scroll_of(tab)))
    }

    /// The window cursor for the pointer: the page's CSS cursor where the
    /// page shows one, a hand over links, otherwise the arrow.
    fn cursor_under_pointer(&self) -> aurea::CursorIcon {
        if self.at_sidebar_edge() {
            return aurea::CursorIcon::ResizeHorizontal;
        }
        if !self.on_page(self.mouse) {
            return aurea::CursorIcon::Default;
        }
        #[cfg(feature = "celeris")]
        if let Some(css) = self.selected().and_then(|tab| self.surfaces.as_ref()?.cursor(tab)) {
            if css != "auto" {
                return cursor_icon(&css);
            }
        }
        if self.link_under_pointer().is_some() {
            aurea::CursorIcon::Pointer
        } else {
            aurea::CursorIcon::Default
        }
    }

    /// Reports the pointer's place over the page, so the engine can update
    /// hover state. Leaving the page reports a point off the page once.
    fn send_pointer_move(&mut self) {
        // A drag that began on the page keeps reporting, clamped to the page, so a
        // selection follows the pointer past the page's edge.
        if self.page_press == Some(0) {
            if let Some((x, y)) = self.page_point_at(clamp_to_area(self.page, self.mouse)) {
                self.page_hover = self.on_page(self.mouse);
                self.command(Command::PagePointerMove { x, y });
                return;
            }
        }
        let inside = self.on_page(self.mouse);
        if !inside && !self.page_hover {
            return;
        }
        self.page_hover = inside;
        let point = if inside { self.page_point() } else { None };
        let (x, y) = point.unwrap_or((-1.0, -1.0));
        self.command(Command::PagePointerMove { x, y });
    }

    /// Tells the page whether to prefer a dark colour scheme: Rune is dark and dark pages are on.
    fn sync_page_scheme(&mut self) {
        let dark = self.registry.borrow().settings().dark_pages && self.theme().is_dark;
        if dark != self.page_dark {
            self.page_dark = dark;
            self.command(Command::PagePrefersDark { dark });
        }
    }

    /// The colours to draw with: the user's choice, or the system's.
    fn theme(&self) -> Theme {
        match self.registry.borrow().settings().theme {
            ThemeChoice::System => Theme::of(self.system_dark),
            ThemeChoice::Light => Theme::LIGHT,
            ThemeChoice::Dark => Theme::DARK,
        }
    }

    /// Paints the engine's latest frame for `tab`. False if there is none.
    fn paint_frame(
        &self,
        _ctx: &mut dyn DrawingContext,
        _area: Area,
        _tab: TabId,
        _family: &str,
        _theme: &Theme,
    ) -> AureaResult<bool> {
        #[cfg(feature = "celeris")]
        if let Some(frame) = self.surfaces.as_ref().and_then(|s| s.frame(_tab)) {
            let scroll = self.scroll_of(_tab);
            let images = self.surfaces.as_ref().and_then(|s| s.images(_tab));
            page::paint(_ctx, _area, &frame, images.as_deref(), scroll, _family)?;
            page::scroll_thumb(_ctx, _area, &frame, scroll, _theme)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Scrolls the tab list by `dy` pixels, within its ends. True when it moved.
    /// How far the tab list scrolls: down the sidebar, or along the one line.
    pub(super) fn max_tab_scroll_now(&self, count: usize) -> f32 {
        let sb = self.sidebar_w();
        if line::active(sb) {
            let selected = self.controller.snapshot().selected.and_then(|id| {
                self.controller.snapshot().tabs.iter().position(|t| t.id == id)
            });
            line::max_scroll(self.size, count, selected)
        } else {
            view::max_tab_scroll(self.size.1, self.downloads.items(), count, sb)
        }
    }

    fn scroll_tabs(&mut self, dy: f32) -> bool {
        let count = self.controller.snapshot().tabs.len();
        let max = self.max_tab_scroll_now(count);
        let before = self.tab_scroll;
        self.tab_scroll = (self.tab_scroll + dy).clamp(0.0, max);
        self.tab_scroll != before
    }

    /// Scrolls the selected page by `dy` pixels. The engine keeps the offset
    /// within the page and repaints when it moves.
    fn scroll_by(&mut self, dy: f32) -> bool {
        if self.selected().is_none() {
            return false;
        }
        self.command(Command::PageScroll { dy });
        true
    }

    fn focus_omnibox(&mut self) {
        self.dock_hidden = false;
        let snapshot = self.controller.snapshot();
        let url = snapshot
            .selected_tab()
            .filter(|t| !crate::browser::navigation::is_internal(&t.url))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        self.omnibox = TextInput::start(&url);
        self.editing = true;
        self.command(Command::ReleaseFocus);
    }

    fn submit_omnibox(&mut self) -> bool {
        self.editing = false;
        let input = std::mem::take(&mut self.omnibox).text;
        match self.selected() {
            Some(tab) => {
                self.command(Command::Navigate { tab, input })
            }
            None => self.command(Command::OpenTab { input: Some(input) }),
        }
    }

    /// Handles one window event. Returns whether to redraw.
    fn event(&mut self, event: &WindowEvent) -> bool {
        self.sync_page_scheme();
        // A release, anywhere, ends a press that was waiting to become a window move. A press
        // on the dock's bar that never moved is a plain click: it focuses the address.
        if matches!(event, WindowEvent::MouseButton { button: MouseButton::Left, pressed: false, .. }) {
            let plain_bar_click = self.window_press.is_some() && dock::controls(self.size).is_some();
            self.window_press = None;
            self.edge_press = None;
            if plain_bar_click {
                self.focus_omnibox();
                return true;
            }
        }
        // The pointer left the window: nothing under it any more, so hover ends.
        if matches!(event, WindowEvent::MouseExited) {
            self.mouse = (-1.0, -1.0);
            self.send_pointer_move();
            return true;
        }
        // Losing the window closes its popups.
        if matches!(event, WindowEvent::Unfocused | WindowEvent::Minimized) {
            let open = self.menu.is_some();
            // The release of a held button may never arrive once the window is left.
            self.resizing = false;
            self.edge_press = None;
            self.tab_press = None;
            self.site_press = None;
            self.window_press = None;
            self.button_press = None;
            if let Some(button) = self.page_press.take() {
                // Off the page, so nothing is clicked.
                self.command(Command::PagePointerUp { x: -1.0, y: -1.0, button });
            }
            self.close_popups();
            return open;
        }
        // Keyboard focus: Tab moves it, Enter and Space press the focused control.
        if let WindowEvent::KeyInput { key, pressed: true, modifiers } = event
            && !self.page_focus
            && self.rename.is_none()
            && self.find.is_none()
            && self.menu.is_none()
        {
            if *key == KeyCode::Tab {
                return self.move_focus(!modifiers.shift);
            }
            if self.focus.is_some() && !self.editing && matches!(key, KeyCode::Enter | KeyCode::Space) {
                let hit = self.focus.take();
                return hit.is_some_and(|hit| self.activate(hit));
            }
            if *key == KeyCode::Escape && self.focus.is_some() && !self.editing {
                self.focus = None;
                return true;
            }
        }
        // An open site's panel takes the arrows, Enter and Escape.
        if self.open_site.is_some()
            && let WindowEvent::KeyInput { key, pressed: true, .. } = event
            && self.menu.is_none()
            && !self.editing
            && self.rename.is_none()
        {
            match key {
                KeyCode::Escape | KeyCode::Enter => {
                    self.open_site = None;
                    return true;
                }
                KeyCode::Left | KeyCode::Up => return self.step_site_page(false),
                KeyCode::Right | KeyCode::Down => return self.step_site_page(true),
                _ => {}
            }
        }
        // The settings card takes Escape before anything else (a menu it opened is closed first).
        if self.settings_open
            && let WindowEvent::KeyInput { key: KeyCode::Escape, pressed: true, .. } = event
            && self.menu.is_none()
        {
            self.settings_open = false;
            return true;
        }
        if self.menu.is_some()
            && let Some(redraw) = self.menu_event(event)
        {
            return redraw;
        }
        if self.rename.is_some()
            && let Some(redraw) = self.rename_event(event)
        {
            return redraw;
        }
        if self.find.is_some()
            && let Some(redraw) = self.find_event(event)
        {
            return redraw;
        }
        if self.page_focus
            && !self.editing
            && let Some(redraw) = self.page_event(event)
        {
            return redraw;
        }
        if self.editing
            && let Some(redraw) = self.omnibox_event(event)
        {
            return redraw;
        }
        match event {
            WindowEvent::FullscreenChanged(on) => {
                self.fullscreen = *on;
                true
            }
            WindowEvent::MouseMove { x, y, .. } => {
                let before = self.hits.at(self.mouse);
                self.mouse = (*x as f32, *y as f32);
                if self.dock_hidden && dock::near_edge(self.size, &self.registry.borrow().settings(), self.mouse) {
                    self.dock_hidden = false;
                    return true;
                }
                if let Some(origin) = self.window_press {
                    let (dx, dy) = (self.mouse.0 - origin.0, self.mouse.1 - origin.1);
                    if (dx * dx + dy * dy).sqrt() >= DRAG_START {
                        self.window_press = None;
                        if let Some(window) = &self.window {
                            let _ = window.start_move();
                        }
                        return true;
                    }
                }
                if let Some(origin) = self.edge_press {
                    let (dx, dy) = (self.mouse.0 - origin.0, self.mouse.1 - origin.1);
                    if (dx * dx + dy * dy).sqrt() >= DRAG_START {
                        self.edge_press = None;
                        self.resizing = true;
                        self.drag_sidebar(self.mouse.0);
                        return true;
                    }
                }
                if self.resizing {
                    self.drag_sidebar(self.mouse.0);
                    return true;
                }
                if let Some(press) = self.site_press.as_mut() {
                    let (dx, dy) = (self.mouse.0 - press.origin.0, self.mouse.1 - press.origin.1);
                    if !press.active && (dx * dx + dy * dy).sqrt() >= DRAG_START {
                        press.active = true;
                    }
                    return press.active;
                }
                if let Some(press) = self.tab_press.as_mut() {
                    let (dx, dy) = (self.mouse.0 - press.origin.0, self.mouse.1 - press.origin.1);
                    if !press.active && (dx * dx + dy * dy).sqrt() >= DRAG_START {
                        press.active = true;
                    }
                    return press.active;
                }
                self.cursor = self.cursor_under_pointer();
                self.send_pointer_move();
                let after = self.hits.at(self.mouse);
                if before == after {
                    return false;
                }
                self.damage = self.hover_damage(before, after);
                true
            }
            WindowEvent::MouseButton { button: MouseButton::Other(raw @ (4 | 5)), pressed: true, x, y, .. } => {
                // The side buttons: back and forward in the selected tab.
                self.mouse = (*x as f32, *y as f32);
                let Some(tab) = self.selected() else { return false };
                if *raw == 4 { self.command(Command::Back(tab)) } else { self.command(Command::Forward(tab)) }
            }
            WindowEvent::MouseButton {
                button: MouseButton::Left,
                pressed: false,
                x,
                y,
                modifiers,
                ..
            } if self.button_press.is_some() => {
                // A chrome button fires on release, and only if the pointer is still on it.
                self.mouse = (*x as f32, *y as f32);
                let pressed = self.button_press.take();
                if self.hits.at(self.mouse) == pressed {
                    self.click(MouseButton::Left, *modifiers, 1)
                } else {
                    true
                }
            }
            WindowEvent::MouseButton {
                button: MouseButton::Left,
                pressed: false,
                x,
                y,
                ..
            } if self.resizing || self.tab_press.is_some() || self.site_press.is_some() => {
                self.mouse = (*x as f32, *y as f32);
                if self.resizing {
                    self.resizing = false;
                    return true;
                }
                if let Some(press) = self.site_press.take() {
                    if !press.active {
                        let snapshot = self.controller.snapshot();
                        return self.select_site(&snapshot, press.site);
                    }
                    // Dropped on another site: its first page moves to the place of that site's first page.
                    let snapshot = self.controller.snapshot();
                    let groups = dock_view::groups(&snapshot);
                    let target = match self.hits.at(self.mouse) {
                        Some(Hit::Site(j)) if j != press.site => j,
                        _ => return true,
                    };
                    let (Some(from), Some(to)) = (groups.get(press.site), groups.get(target)) else { return true };
                    let Some(index) = snapshot.tabs.iter().position(|t| Some(t.id) == to.tabs.first().copied()) else { return true };
                    return self.command(Command::MoveTab { tab: from.tabs[0], index });
                }
                let press = self.tab_press.take();
                match press {
                    Some(press) if press.active => {
                        let snapshot = self.controller.snapshot();
                        let index = if line::active(self.sidebar_w()) {
                            let size = self.size;
                            let selected = snapshot.selected.and_then(|id| snapshot.tabs.iter().position(|t| t.id == id));
                            line::drop_index(size, snapshot.tabs.len(), selected, self.tab_scroll, self.mouse.0)
                        } else {
                            view::drop_index(self.mouse.1, self.tab_scroll, snapshot.tabs.len())
                        };
                        self.command(Command::MoveTab { tab: press.tab, index })
                    }
                    _ => true,
                }
            }
            WindowEvent::MouseButton {
                button,
                pressed: true,
                x,
                y,
                modifiers,
                click_count,
                ..
            } => {
                self.mouse = (*x as f32, *y as f32);
                if *button == MouseButton::Left && self.at_sidebar_edge() {
                    self.edge_press = Some(self.mouse);
                    return true;
                }
                // Chrome buttons act when the press is released on them, not on the press.
                if *button == MouseButton::Left
                    && let Some(hit) = self.hits.at(self.mouse)
                    && matches!(hit, Hit::Back | Hit::Forward | Hit::Reload | Hit::Menu | Hit::NewTab | Hit::Sidebar)
                {
                    self.button_press = Some(hit);
                    return true;
                }
                self.click(*button, *modifiers, u32::from(*click_count).max(1))
            }
            WindowEvent::MouseButton {
                button,
                pressed: false,
                x,
                y,
                ..
            } if button_code(*button).is_some() && self.page_press == button_code(*button) => {
                self.mouse = (*x as f32, *y as f32);
                self.page_press = None;
                // Released off the page, the press clicks nothing: the point is off the page.
                let (x, y) = if self.on_page(self.mouse) { self.page_point().unwrap_or((-1.0, -1.0)) } else { (-1.0, -1.0) };
                self.command(Command::PagePointerUp { x, y, button: button_code(*button).unwrap_or(0) })
            }
            WindowEvent::Scroll(scroll) if self.settings_open => {
                let max = settings::max_scroll(self.size);
                let before = self.settings_scroll;
                self.settings_scroll = (self.settings_scroll - scroll.delta_y as f32).clamp(0.0, max);
                self.settings_scroll != before
            }
            WindowEvent::Scroll(scroll) if self.console_card().is_some_and(|card| card.contains(self.mouse)) => {
                // The wheel over the console scrolls its lines, and never reaches the page.
                let lines = self.selected().and_then(|t| self.console.get(&t)).map_or(0, Vec::len);
                let body = self.console_card().map_or(0.0, |card| dock::console_parts(card).body.h);
                let max = dock::console_max(lines, body);
                let before = self.console_scroll;
                self.console_scroll = (self.console_scroll + scroll.delta_y as f32).clamp(0.0, max);
                self.console_scroll != before
            }
            WindowEvent::Scroll(scroll) if self.sites_under_pointer().is_some() => {
                // The wheel over the site cells scrolls them when they do not all fit.
                let Some((region, vertical, count)) = self.sites_under_pointer() else { return false };
                let max = dock::max_site_scroll(region, vertical, count);
                let before = self.site_scroll;
                self.site_scroll = (self.site_scroll - scroll.delta_y as f32).clamp(0.0, max);
                self.site_scroll != before
            }
            WindowEvent::Scroll(scroll) if self.page_panel().is_some_and(|(panel, _)| panel.contains(self.mouse)) => {
                // The wheel over the open site's panel scrolls its pages when they do not fit.
                let max = self.page_panel().map_or(0.0, |(_, max)| max);
                let before = self.page_scroll;
                self.page_scroll = (self.page_scroll - scroll.delta_y as f32).clamp(0.0, max);
                self.page_scroll != before
            }
            WindowEvent::Scroll(scroll) if scroll.modifiers.command() => {
                // Ctrl with the wheel zooms the page and never reaches it.
                self.on_page(self.mouse) && scroll.delta_y != 0.0 && self.zoom_step(scroll.delta_y > 0.0)
            }
            WindowEvent::Scroll(scroll)
                if view::tab_list(self.size.1, self.downloads.items(), self.sidebar_w()).contains(self.mouse) =>
            {
                self.scroll_tabs(-scroll.delta_y as f32)
            }
            WindowEvent::Scroll(scroll) => {
                // Scrolling the page down hides a dock that asks for it; scrolling up brings it back.
                if self.on_page(self.mouse) && scroll.delta_y != 0.0 && self.registry.borrow().settings().hide_on_scroll {
                    let hide = scroll.delta_y < 0.0;
                    self.dock_hidden = hide;
                }
                // The engine dispatches the wheel and scrolls unless the page prevents it.
                if self.on_page(self.mouse)
                    && let Some((x, y)) = self.page_point()
                {
                    self.command(Command::PageWheel { x, y, dy: -scroll.delta_y as f32 });
                }
                false
            }
            WindowEvent::KeyInput {
                key,
                pressed: true,
                modifiers,
            } => self.shortcut(
                *key,
                modifiers.command(),
                modifiers.shift,
                modifiers.alt,
            ),
            WindowEvent::ThemeChanged { dark } => {
                self.system_dark = *dark;
                self.sync_page_scheme();
                true
            }
            _ => false,
        }
    }

    /// Input while a context menu is open: a click picks or dismisses,
    /// Escape dismisses. `None` lets the event fall through.
    /// Opens the page's `<select>` popup under the select's box (`rect`, page coordinates).
    fn open_select_popup(&mut self, tab: TabId, options: Vec<crate::engine::SelectOption>, selected: usize, rect: [f32; 4]) -> bool {
        if self.selected() != Some(tab) {
            return false;
        }
        // The rect is in content coordinates: scrolled, then scaled by the zoom to window pixels.
        let scale = self.zoom_of(Some(tab));
        let scroll = self.scroll_of(tab);
        let at = (self.page.x + rect[0] * scale, self.page.y + (rect[1] + rect[3] - scroll) * scale);
        // Option groups get a heading row; disabled options stay listed but cannot be chosen.
        let mut items = Vec::new();
        let mut group: Option<String> = None;
        let mut highlight = None;
        for (index, option) in options.into_iter().enumerate() {
            match &option.group {
                Some(name) if group.as_ref() != Some(name) => {
                    items.push((name.clone(), MenuAction::SelectGroup));
                    group = Some(name.clone());
                }
                Some(_) => {}
                None => group = None,
            }
            if index == selected && !option.disabled {
                highlight = Some(items.len());
            }
            let action = if option.disabled { MenuAction::SelectDisabled } else { MenuAction::SelectOption(index) };
            items.push((option.label, action));
        }
        let Some(mut menu) = menu::Menu::anchored(at, items) else {
            return false;
        };
        menu.set_highlight(highlight);
        self.menu = Some(menu);
        self.select = Some(SelectPopup { typed: String::new(), typed_at: None });
        true
    }

    /// Keys and text for an open `<select>` popup: arrows move, Enter chooses, Escape closes, and
    /// typed letters jump to the first option starting with them.
    fn select_key(&mut self, event: &WindowEvent) -> Option<bool> {
        match event {
            WindowEvent::KeyInput { key: KeyCode::Down, pressed: true, .. } => {
                self.select.as_mut()?.typed.clear();
                self.menu.as_mut()?.move_highlight(1);
                Some(true)
            }
            WindowEvent::KeyInput { key: KeyCode::Up, pressed: true, .. } => {
                self.select.as_mut()?.typed.clear();
                self.menu.as_mut()?.move_highlight(-1);
                Some(true)
            }
            WindowEvent::KeyInput { key: KeyCode::Enter, pressed: true, .. } => {
                let index = self.menu.as_ref()?.highlight()?;
                self.choose_select(index)
            }
            WindowEvent::TextInput { text } => {
                let select = self.select.as_mut()?;
                select.push_typed(text, std::time::Instant::now());
                let typed = select.typed.to_lowercase();
                let menu = self.menu.as_mut()?;
                let found = (0..menu.labels().len())
                    .find(|&i| !menu.is_inert(i) && menu.labels()[i].to_lowercase().starts_with(&typed));
                menu.set_highlight(found.or(menu.highlight()));
                Some(true)
            }
            _ => None,
        }
    }

    /// Chooses option `index` of the open `<select>`, which closes the popup.
    fn choose_select(&mut self, index: usize) -> Option<bool> {
        self.menu = None;
        self.select = None;
        self.command(Command::PageSelectChoose { index });
        Some(true)
    }

    fn menu_event(&mut self, event: &WindowEvent) -> Option<bool> {
        if self.select.is_some() {
            if let Some(redraw) = self.select_key(event) {
                return Some(redraw);
            }
            if matches!(event, WindowEvent::KeyInput { key: KeyCode::Escape, pressed: true, .. }) {
                self.select = None;
            }
            // A scroll closes the popup and still scrolls the page.
            if matches!(event, WindowEvent::Scroll(_)) {
                self.menu = None;
                self.select = None;
                return None;
            }
        }
        match event {
            WindowEvent::MouseMove { x, y, .. } => {
                self.mouse = (*x as f32, *y as f32);
                Some(true)
            }
            WindowEvent::MouseButton {
                pressed: true,
                x,
                y,
                ..
            } => {
                self.mouse = (*x as f32, *y as f32);
                // A heading or a disabled option takes no click, and the popup stays open.
                if self.select.is_some()
                    && self.menu.as_ref().and_then(|m| m.pick(self.size, self.mouse)).is_some_and(|a| {
                        matches!(a, MenuAction::SelectDisabled | MenuAction::SelectGroup)
                    })
                {
                    return Some(true);
                }
                let picked = self.menu.take().and_then(|m| m.pick(self.size, self.mouse));
                self.select = None;
                match picked {
                    Some(MenuAction::SelectOption(index)) => {
                        self.command(Command::PageSelectChoose { index });
                    }
                    Some(MenuAction::SelectDisabled | MenuAction::SelectGroup | MenuAction::Separator) => {}
                    Some(MenuAction::Command(command)) => {
                        self.command(command);
                    }
                    Some(MenuAction::Window(request)) => self.requests.push(request),
                    Some(MenuAction::NewProfile) => {
                        self.new_profile_for_workspace();
                    }
                    Some(MenuAction::Rename(target)) => self.start_rename(target),
                    Some(MenuAction::Download(id, action)) => {
                        self.download_action(id, action);
                    }
                    Some(MenuAction::Copy(text)) => {
                        let _ = aurea::window::clipboard::set_text(&text);
                    }
                    Some(MenuAction::SetLanguage(choice)) => self.set_language(choice),
                    Some(MenuAction::SetSitesEdge(edge)) => {
                        self.registry.borrow_mut().change_settings(|s| s.sites_edge = edge);
                    }
                    Some(MenuAction::SetBarEdge(edge)) => {
                        self.registry.borrow_mut().change_settings(|s| s.bar_edge = edge);
                    }
                    Some(MenuAction::SetTheme(choice)) => {
                        self.registry.borrow_mut().change_settings(|s| s.theme = choice);
                    }
                    Some(MenuAction::Run(shortcut)) => {
                        self.perform(shortcut);
                    }
                    Some(MenuAction::Open(url)) => {
                        self.omnibox = TextInput::start(&url);
                        self.submit_omnibox();
                    }
                    Some(MenuAction::ToggleSiteIcons) => {
                        self.registry.borrow_mut().change_settings(|s| s.show_icons = !s.show_icons);
                    }
                    None => {}
                }
                Some(true)
            }
            WindowEvent::KeyInput {
                key: KeyCode::Escape,
                pressed: true,
                ..
            } => {
                self.menu = None;
                Some(true)
            }
            _ => None,
        }
    }

    /// The page answered a right click: unless it drew its own menu, show Rune's,
    /// with the link from the page when there is one.
    fn context_menu_answer(&mut self, tab: TabId, prevented: bool, link: Option<String>, selection: String, field: bool) -> bool {
        let at = self.pending_menu_at.take();
        if prevented || self.selected() != Some(tab) {
            return false;
        }
        let snapshot = self.controller.snapshot();
        let base = snapshot.selected_tab().map(|t| t.url.clone()).unwrap_or_default();
        let url = link.and_then(|href| crate::browser::navigation::resolve_link(&base, &href));
        let at = at.unwrap_or(self.mouse);
        let image = if url.is_none() { self.image_under(tab, at).and_then(|src| crate::browser::navigation::resolve_link(&base, &src)) } else { None };
        let selection = (!selection.is_empty()).then_some(selection);
        self.open_page_menu(at, url, image, selection, field)
    }

    /// The command for a Ctrl or Shift click on a link at `point` of the selected page: Ctrl
    /// opens it in a background tab, Shift in a new tab. `None` for a plain click or no link.
    #[cfg(feature = "celeris")]
    fn modified_link_click(&self, point: (f32, f32), modifiers: aurea::Modifiers) -> Option<Command> {
        let tab = self.selected()?;
        let href = self
            .surfaces
            .as_ref()
            .and_then(|s| s.frame(tab))
            .and_then(|frame| page::link_at(&frame, point).map(str::to_string));
        let base = self.controller.snapshot().tabs.iter().find(|t| t.id == tab).map(|t| t.url.clone())?;
        let url = crate::browser::navigation::resolve_link(&base, &href?)?;
        modified_click_command(modifiers.ctrl || modifiers.meta, modifiers.shift, url)
    }

    #[cfg(not(feature = "celeris"))]
    fn modified_link_click(&self, _point: (f32, f32), _modifiers: aurea::Modifiers) -> Option<Command> {
        None
    }

    /// A middle press the page did not prevent opens the link under it in a background tab.
    fn middle_pressed(&mut self, tab: TabId, x: f32, y: f32, prevented: bool) -> bool {
        let _ = (tab, x, y);
        if prevented {
            return false;
        }
        #[cfg(feature = "celeris")]
        {
            let href = self
                .surfaces
                .as_ref()
                .and_then(|s| s.frame(tab))
                .and_then(|frame| page::link_at(&frame, (x, y)).map(str::to_string));
            let snapshot = self.controller.snapshot();
            let base = snapshot.tabs.iter().find(|t| t.id == tab).map(|t| t.url.clone());
            if let (Some(href), Some(base)) = (href, base)
                && let Some(url) = crate::browser::navigation::resolve_link(&base, &href)
            {
                return self.command(Command::OpenBackgroundTab { url });
            }
        }
        false
    }

    /// The menu for a right click on the page: link actions on a link,
    /// navigation and zoom elsewhere.
    /// The source of the image at `at` (window coordinates) on the page of `tab`, if any.
    #[cfg(feature = "celeris")]
    fn image_under(&self, tab: TabId, at: (f32, f32)) -> Option<String> {
        let point = self.page_point_at(at)?;
        let frame = self.surfaces.as_ref()?.frame(tab)?;
        page::image_at(&frame, point).map(str::to_string)
    }

    #[cfg(not(feature = "celeris"))]
    fn image_under(&self, _tab: TabId, _at: (f32, f32)) -> Option<String> {
        None
    }

    fn open_page_menu(
        &mut self,
        at: (f32, f32),
        link: Option<String>,
        image: Option<String>,
        selection: Option<String>,
        field: bool,
    ) -> bool {
        let Some(tab) = self.selected() else { return false };
        if field {
            // In a text field the page's own editing keys do the work: the menu sends them.
            let items = vec![
                (self.lang.text(Text::MenuUndo).to_string(), MenuAction::Command(page_chord("z", "KeyZ", false))),
                (self.lang.text(Text::MenuRedo).to_string(), MenuAction::Command(page_chord("y", "KeyY", false))),
                (String::new(), MenuAction::Separator),
                (self.lang.text(Text::MenuCut).to_string(), MenuAction::Command(page_chord("x", "KeyX", false))),
                (self.lang.text(Text::MenuCopy).to_string(), MenuAction::Command(page_chord("c", "KeyC", false))),
                (self.lang.text(Text::MenuPaste).to_string(), MenuAction::Command(page_chord("v", "KeyV", false))),
                (String::new(), MenuAction::Separator),
                (self.lang.text(Text::MenuSelectAll).to_string(), MenuAction::Command(page_chord("a", "KeyA", false))),
            ];
            self.menu = menu::Menu::anchored(at, items);
            return self.menu.is_some();
        }
        let snapshot = self.controller.snapshot();
        let can_back = snapshot.selected_tab().is_some_and(|t| t.can_go_back);
        let can_forward = snapshot.selected_tab().is_some_and(|t| t.can_go_forward);
        let mut items = Vec::new();
        if let Some(text) = selection {
            // Copy and search take the selection; the search opens in a new tab.
            let shown = short_label(&text);
            let search = self.lang.text(Text::MenuSearchFor).replace("{}", &shown);
            items.push((self.lang.text(Text::MenuCopy).to_string(), MenuAction::Copy(text.clone())));
            items.push((search, MenuAction::Command(Command::OpenTab { input: Some(text) })));
            items.push((String::new(), MenuAction::Separator));
        }
        if let Some(url) = link {
            items.push((
                self.lang.text(Text::MenuOpenLinkNewTab).to_string(),
                MenuAction::Command(Command::OpenTab { input: Some(url.clone()) }),
            ));
            items.push((
                self.lang.text(Text::MenuOpenLinkBackground).to_string(),
                MenuAction::Command(Command::OpenBackgroundTab { url: url.clone() }),
            ));
            items.push((self.lang.text(Text::MenuCopyLink).to_string(), MenuAction::Copy(url)));
        } else {
            if let Some(src) = image {
                items.push((
                    self.lang.text(Text::MenuOpenImageNewTab).to_string(),
                    MenuAction::Command(Command::OpenTab { input: Some(src.clone()) }),
                ));
                items.push((self.lang.text(Text::MenuCopyImageAddress).to_string(), MenuAction::Copy(src)));
                items.push((String::new(), MenuAction::Separator));
            }
            if can_back {
                items.push((self.lang.text(Text::MenuBack).to_string(), MenuAction::Command(Command::Back(tab))));
            }
            if can_forward {
                items.push((self.lang.text(Text::MenuForward).to_string(), MenuAction::Command(Command::Forward(tab))));
            }
            items.push((self.lang.text(Text::MenuReload).to_string(), MenuAction::Command(Command::Reload(tab))));
            items.push((
                self.lang.text(Text::MenuResetZoom).to_string(),
                MenuAction::Command(Command::PageZoom { factor: 1.0 }),
            ));
        }
        self.menu = menu::Menu::anchored(at, items);
        self.menu.is_some()
    }

    /// The menu on the sidebar's empty space: settings that show in the sidebar.
    fn open_sidebar_menu(&mut self) -> bool {
        let settings = self.registry.borrow().settings();
        let check = |on: bool| if on { menu::CHECK } else { "" };
        let mut items = vec![(
            format!("{}{}", check(settings.show_icons), self.lang.text(Text::ShowSiteIcons)),
            MenuAction::ToggleSiteIcons,
        )];
        items.push((String::new(), MenuAction::Separator));
        items.push((self.lang.text(Text::ThemeGroup).to_string(), MenuAction::SelectGroup));
        let themes = [
            (ThemeChoice::System, Text::ThemeSystem),
            (ThemeChoice::Light, Text::ThemeLight),
            (ThemeChoice::Dark, Text::ThemeDark),
        ];
        for (choice, text) in themes {
            items.push((
                format!("{}{}", check(settings.theme == choice), self.lang.text(text)),
                MenuAction::SetTheme(choice),
            ));
        }
        self.menu = menu::Menu::new(self.mouse, items);
        self.anim.set(view::Anim::Menu, 0.0);
        true
    }

    fn open_tab_menu(&mut self, tab: TabId) -> bool {
        let snapshot = self.controller.snapshot();
        let Some(this) = snapshot.tabs.iter().find(|t| t.id == tab) else {
            return false;
        };
        let mut items = Vec::new();
        let (pin, pinned) = if this.pinned {
            (Text::UnpinTab, false)
        } else {
            (Text::PinTab, true)
        };
        items.push((
            self.lang.text(pin).to_string(),
            MenuAction::Command(Command::SetPinned { tab, pinned }),
        ));
        for (i, workspace) in snapshot.workspaces.iter().enumerate() {
            if workspace.id != snapshot.workspace {
                let name = view::workspace_label(self, workspace, i);
                let label = self.lang.text(Text::MoveTo).replace("{}", &name);
                let command = Command::MoveTabToWorkspace {
                    tab,
                    workspace: workspace.id,
                };
                items.push((label, MenuAction::Command(command)));
            }
        }
        items.push((
            self.lang.text(Text::CloseTab).to_string(),
            MenuAction::Command(Command::CloseTab(tab)),
        ));
        self.menu = menu::Menu::new(self.mouse, items);
        self.anim.set(view::Anim::Menu, 0.0);
        true
    }

    /// The one-line layout's downloads button: every download, each opening its file.
    fn open_downloads_menu(&mut self) -> bool {
        let items: Vec<(String, MenuAction)> = self
            .downloads
            .items()
            .iter()
            .map(|d| (d.name(), MenuAction::Download(d.id, DownloadAction::Open)))
            .collect();
        self.menu = menu::Menu::new(self.mouse, items);
        if self.menu.is_none() {
            return false;
        }
        self.anim.set(view::Anim::Menu, 0.0);
        true
    }

    fn open_download_menu(&mut self, id: u64) -> bool {
        let Some(download) = self.downloads.get(id) else {
            return false;
        };
        let saved = !download.path.as_os_str().is_empty();
        let mut items = Vec::new();
        if saved && download.state == DownloadState::Done {
            items.push((Text::OpenFile, DownloadAction::Open));
        }
        if saved {
            items.push((Text::ShowInFolder, DownloadAction::Reveal));
        }
        items.push((Text::RemoveFromList, DownloadAction::Remove));
        let items = items
            .into_iter()
            .map(|(text, action)| {
                let label = self.lang.text(text).to_string();
                (label, MenuAction::Download(id, action))
            })
            .collect();
        self.menu = menu::Menu::new(self.mouse, items);
        self.anim.set(view::Anim::Menu, 0.0);
        true
    }

    /// Opens, shows or forgets a download. True when the list changed.
    fn download_action(&mut self, id: u64, action: DownloadAction) -> bool {
        let Some(download) = self.downloads.get(id) else {
            return false;
        };
        let path = download.path.clone();
        let result = match action {
            DownloadAction::Remove => return self.downloads.remove(id),
            DownloadAction::Open if download.state != DownloadState::Done => return false,
            _ if path.as_os_str().is_empty() => return false,
            DownloadAction::Open => aurea::files::open_path(&path),
            DownloadAction::Reveal => aurea::files::reveal_path(&path),
        };
        if let Err(e) = result {
            log::warn!(target: "ui", "could not open {}: {e:?}", path.display());
        }
        false
    }

    /// Moves to the workspace before or after the current one, wrapping.
    fn cycle_workspace(&mut self, forward: bool) -> bool {
        let snapshot = self.controller.snapshot();
        let n = snapshot.workspaces.len();
        let Some(i) = snapshot
            .workspaces
            .iter()
            .position(|w| w.id == snapshot.workspace)
        else {
            return false;
        };
        let next = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        self.command(Command::SwitchWorkspace(snapshot.workspaces[next].id))
    }

    /// A press while the settings card is open: its controls act, a press outside
    /// the card closes it. Always consumed, so nothing under the card reacts.
    fn settings_click(&mut self, button: MouseButton) -> bool {
        let size = self.size;
        if button != MouseButton::Left {
            return false;
        }
        use crate::storage::settings::{BarStyle, TabLayout};
        match settings::item_at(size, self.mouse, self.settings_scroll) {
            Some(settings::Item::Theme(choice)) => {
                self.registry.borrow_mut().change_settings(|s| s.theme = choice);
            }
            Some(settings::Item::Preset(preset)) => {
                let (sites, bar) = preset.edges();
                self.registry.borrow_mut().change_settings(|s| {
                    s.tabs = TabLayout::Dock;
                    s.sites_edge = sites;
                    s.bar_edge = bar;
                });
            }
            Some(settings::Item::Mode(layout)) => {
                self.registry.borrow_mut().change_settings(|s| s.tabs = layout);
            }
            Some(item @ (settings::Item::SitesEdge | settings::Item::BarEdge)) => {
                let sites = item == settings::Item::SitesEdge;
                let mut items = Vec::new();
                for (edge, text) in [
                    (Edge::Left, Text::EdgeLeft),
                    (Edge::Top, Text::EdgeTop),
                    (Edge::Right, Text::EdgeRight),
                    (Edge::Bottom, Text::EdgeBottom),
                ] {
                    let action = if sites { MenuAction::SetSitesEdge(edge) } else { MenuAction::SetBarEdge(edge) };
                    items.push((self.lang.text(text).to_string(), action));
                }
                self.menu = menu::Menu::anchored(settings::menu_at(size, self.settings_scroll, item), items);
                self.anim.set(view::Anim::Menu, 0.0);
            }
            Some(settings::Item::Floating) => {
                self.registry.borrow_mut().change_settings(|s| {
                    s.bar_style = if s.bar_style == BarStyle::Floating { BarStyle::Fixed } else { BarStyle::Floating };
                });
            }
            Some(settings::Item::Place(place)) => {
                if self.registry.borrow().settings().bar_style == BarStyle::Floating {
                    self.registry.borrow_mut().change_settings(|s| s.bar_place = place);
                }
            }
            Some(settings::Item::HideScroll) => {
                self.registry.borrow_mut().change_settings(|s| s.hide_on_scroll = !s.hide_on_scroll);
            }
            Some(settings::Item::PagePictures) => {
                self.registry.borrow_mut().change_settings(|s| s.page_pictures = !s.page_pictures);
            }
            Some(settings::Item::Blend) => {
                self.registry.borrow_mut().change_settings(|s| s.blend = !s.blend);
            }
            Some(settings::Item::Icons) => {
                self.registry.borrow_mut().change_settings(|s| s.show_icons = !s.show_icons);
            }
            Some(settings::Item::DarkPages) => {
                self.registry.borrow_mut().change_settings(|s| s.dark_pages = !s.dark_pages);
            }
            Some(settings::Item::Language) => {
                let choices = [
                    (LanguageChoice::System, Text::LangSystem),
                    (LanguageChoice::English, Text::LangEnglish),
                    (LanguageChoice::Korean, Text::LangKorean),
                ];
                let items = choices
                    .into_iter()
                    .map(|(choice, text)| (self.lang.text(text).to_string(), MenuAction::SetLanguage(choice)))
                    .collect();
                self.menu = menu::Menu::anchored(settings::menu_at(size, self.settings_scroll, settings::Item::Language), items);
                self.anim.set(view::Anim::Menu, 0.0);
            }
            Some(settings::Item::Done) => self.settings_open = false,
            None => {
                if !settings::card_contains(size, self.mouse) {
                    self.settings_open = false;
                }
            }
        }
        true
    }

    /// Changes the language everywhere: this window, and the pages Rune draws.
    fn set_language(&mut self, choice: LanguageChoice) {
        self.registry.borrow_mut().change_settings(|s| s.language = choice);
        self.lang = Lang::resolve(choice);
        #[cfg(feature = "celeris")]
        crate::engine::celeris::set_page_language(self.lang.tag());
    }

    fn click(&mut self, button: MouseButton, modifiers: aurea::Modifiers, clicks: u32) -> bool {
        // A pointer press moves keyboard focus off the controls.
        self.focus = None;
        if let Some(rename) = &self.rename {
            if view::rename_area(rename.target, self.sidebar_w(), self.size.1).contains(self.mouse) {
                return false;
            }
            self.rename = None;
        }
        if self.settings_open {
            return self.settings_click(button);
        }
        let snapshot = self.controller.snapshot();
        self.sync_dock(&snapshot);
        let zoom = self.zoom_of(snapshot.selected_tab().map(|t| t.id));
        let hit = view::hit_test(self.size, &snapshot, self.downloads.items(), zoom, self.tab_scroll, self.sidebar_w(), self.open_site.as_deref(), self.shown_now(), self.mouse);
        let was_editing = std::mem::replace(&mut self.editing, false);
        // A click outside the open site's panel closes it; the click still goes where it points.
        if self.open_site.is_some() && !matches!(hit, Some(Hit::Site(_) | Hit::SitePage(_) | Hit::CloseTab(_))) {
            // A press that lands on the page only closes the panel; the page does not see it.
            let on_page = self.on_page(self.mouse);
            self.open_site = None;
            if on_page {
                return true;
            }
        }
        let tab = self.selected();
        // Chrome takes the keyboard back; a click on the page gives it to the page below.
        self.page_focus = false;
        self.page_press = None;
        self.page_key_text = None;
        self.end_page_composition();
        if button == MouseButton::Left
            && hit.is_none()
            && let Some((_, control)) = self.control_under_pointer()
            && !is_text_control(&control.kind)
        {
            return self.use_control(control);
        }
        // Ctrl+click opens a link in a background tab; the page never sees it. A middle
        // press goes to the page, which reports it back (see `middle_pressed`).
        let background = button == MouseButton::Left && modifiers.command();
        if background && hit.is_none() && tab.is_some()
            && let Some(url) = self.link_under_pointer()
        {
            return self.command(Command::OpenBackgroundTab { url }) || was_editing;
        }
        // The window's own caption buttons, and the top band to drag the window by.
        if button == MouseButton::Left {
            if self.window.is_some()
                && let Some(caption) = view::caption_at(self.size, self.mouse)
            {
                return self.caption_pressed(caption);
            }
            if hit.is_none() && self.drag_region(self.mouse) {
                if clicks >= 2 {
                    self.toggle_maximized();
                } else {
                    self.window_press = Some(self.mouse);
                }
                return was_editing;
            }
        }
        // A new tab: its large field takes focus, and a tile opens its page.
        if button == MouseButton::Left
            && snapshot.selected_tab().is_some_and(|t| t.state == LoadState::Internal)
        {
            let page = view::layout(self.size, self.shown_now(), self.sidebar_w()).page;
            let visits = self.history.most_visited(snapshot.profile, 8);
            if let Some(i) = view::new_tab_tiles(page, visits.len()).iter().position(|a| a.contains(self.mouse)) {
                self.omnibox = TextInput::start(&visits[i].url);
                return self.submit_omnibox();
            }
            if view::new_tab_field(page).contains(self.mouse) {
                self.focus_omnibox();
                return true;
            }
        }
        // A click on a suggestion row chooses it.
        // A click in the panel keeps it open: on its rows it chooses, on its field it places the caret.
        if button == MouseButton::Left && was_editing {
            self.editing = true;
            let rows = self.suggestion_rows();
            let new_tab = snapshot_is_new_tab(self);
            let l = view::layout(self.size, self.shown_now(), self.sidebar_w());
            if let Some(i) = view::suggestion_at(&l, new_tab, rows.len(), self.mouse) {
                let row = rows[i].clone();
                return self.accept_suggestion(row);
            }
            if view::panel_contains(&l, new_tab, rows.len(), self.mouse) {
                return true;
            }
            // A click outside the panel ends editing; the click itself still happens.
            self.editing = false;
        }
        // An error page's own controls.
        if button == MouseButton::Left
            && let Some(id) = tab
            && snapshot.selected_tab().is_some_and(|t| matches!(t.state, crate::browser::LoadState::Failed(_) | crate::browser::LoadState::Crashed))
        {
            let controls = view::error_controls(view::layout(self.size, self.shown_now(), self.sidebar_w()).page);
            if controls.reload.contains(self.mouse) {
                return self.command(Command::Reload(id));
            }
            if controls.back.contains(self.mouse) {
                return self.command(Command::Back(id));
            }
            if controls.details.contains(self.mouse) {
                self.details_open = !self.details_open;
                return true;
            }
        }
        match (button, hit) {
            (MouseButton::Left, None) if self.on_page(self.mouse) && tab.is_some() => {
                let (x, y) = self.page_point().unwrap_or((0.0, 0.0));
                // Ctrl or Shift on a link opens it in a new tab, and the page does not see the click.
                if let Some(command) = self.modified_link_click((x, y), modifiers) {
                    return self.command(command) || was_editing;
                }
                // The engine hit-tests the page, runs its scripts, and follows links.
                self.page_focus = true;
                self.page_press = Some(0);
                self.command(Command::PagePointerDown { x, y, button: 0, clicks }) || was_editing
            }
            (MouseButton::Middle, None) if self.on_page(self.mouse) && tab.is_some() => {
                self.page_press = Some(1);
                let (x, y) = self.page_point().unwrap_or((0.0, 0.0));
                self.command(Command::PagePointerDown { x, y, button: 1, clicks: 1 }) || was_editing
            }
            (MouseButton::Left, Some(Hit::Zoom)) => self.set_zoom(1.0),
            (MouseButton::Left, Some(Hit::Sidebar)) => self.toggle_sidebar(),
            (MouseButton::Left, Some(Hit::Menu)) => self.open_main_menu(),
            (MouseButton::Right, None) if self.on_page(self.mouse) && tab.is_some() => {
                // The page answers with a ContextMenu event; the menu opens then, unless it drew its own.
                self.page_press = Some(2);
                self.pending_menu_at = Some(self.mouse);
                let (x, y) = self.page_point().unwrap_or((0.0, 0.0));
                self.command(Command::PagePointerDown { x, y, button: 2, clicks: 1 });
                self.command(Command::PageContextMenu { x, y })
            }
            (MouseButton::Left, Some(Hit::Omnibox)) => {
                self.focus_omnibox();
                true
            }
            (MouseButton::Left, Some(Hit::NewTab)) => {
                self.command(Command::OpenTab { input: None });
                self.focus_omnibox();
                true
            }
            (MouseButton::Left, Some(Hit::Site(index))) => {
                self.site_press = Some(SitePress { site: index, origin: self.mouse, active: false });
                was_editing
            }
            (MouseButton::Left, Some(Hit::SitePage(id))) => {
                self.open_site = None;
                self.command(Command::SelectTab(id))
            }
            (MouseButton::Middle, Some(Hit::SitePage(id))) => self.command(Command::CloseTab(id)),
            (MouseButton::Left, Some(Hit::Tab(id))) => {
                self.tab_press = Some(TabPress { tab: id, origin: self.mouse, active: false });
                self.command(Command::SelectTab(id)) || was_editing
            }
            (MouseButton::Right, Some(Hit::Tab(id) | Hit::CloseTab(id))) => self.open_tab_menu(id),
            (MouseButton::Right, None) if view::layout(self.size, self.shown_now(), self.sidebar_w()).sidebar.contains(self.mouse) => {
                self.open_sidebar_menu()
            }
            (MouseButton::Left, Some(Hit::Profile)) => self.open_profile_menu(),
            (MouseButton::Left, Some(Hit::Downloads)) => self.open_downloads_menu() || was_editing,
            (MouseButton::Left, Some(Hit::MemoryReload)) => {
                let tab = self.selected();
                tab.is_some_and(|tab| self.command(Command::Reload(tab)))
            }
            (MouseButton::Left, Some(Hit::ConsoleClear)) => {
                if let Some(tab) = self.selected() {
                    self.console.entry(tab).or_default().clear();
                }
                self.console_scroll = 0.0;
                true
            }
            (MouseButton::Left, Some(Hit::NoticeClose)) => {
                self.notice_dismissed = self.selected();
                true
            }
            (MouseButton::Left, Some(Hit::ConsoleClose)) => {
                self.console_open = false;
                self.console_scroll = 0.0;
                true
            }
            (MouseButton::Left, Some(Hit::Download(id))) => {
                self.download_action(id, DownloadAction::Open) || was_editing
            }
            (MouseButton::Right, Some(Hit::Download(id))) => self.open_download_menu(id),
            (MouseButton::Left, Some(Hit::CloseTab(id)))
            | (MouseButton::Middle, Some(Hit::Tab(id))) => {
                self.command(Command::CloseTab(id))
            }
            (MouseButton::Left, Some(Hit::Back)) => {
                tab.is_some_and(|t| self.command(Command::Back(t)))
            }
            (MouseButton::Left, Some(Hit::Forward)) => {
                tab.is_some_and(|t| self.command(Command::Forward(t)))
            }
            (MouseButton::Left, Some(Hit::Reload)) => tab.is_some_and(|t| self.reload_or_stop(t)),
            _ => was_editing,
        }
    }

    fn reload_or_stop(&mut self, tab: TabId) -> bool {
        self.command(Command::Stop(tab)) || self.command(Command::Reload(tab))
    }

    fn cycle_tab(&mut self, forward: bool) -> bool {
        let snapshot = self.controller.snapshot();
        let n = snapshot.tabs.len();
        let Some(i) = snapshot
            .tabs
            .iter()
            .position(|t| Some(t.id) == snapshot.selected)
        else {
            return false;
        };
        let next = if forward {
            (i + 1) % n
        } else {
            (i + n - 1) % n
        };
        self.command(Command::SelectTab(snapshot.tabs[next].id))
    }

    /// Carries out a browser shortcut, from the keyboard or from a page.
    fn perform(&mut self, shortcut: Shortcut) -> bool {
        let tab = self.selected();
        match shortcut {
            Shortcut::NewTab => {
                self.command(Command::OpenTab { input: None });
                self.focus_omnibox();
                true
            }
            Shortcut::CloseTab => tab.is_some_and(|t| self.command(Command::CloseTab(t))),
            Shortcut::ReopenClosedTab => self.command(Command::ReopenClosedTab),
            Shortcut::FocusOmnibox => {
                self.focus_omnibox();
                true
            }
            Shortcut::NextTab => self.cycle_tab(true),
            Shortcut::PreviousTab => self.cycle_tab(false),
            Shortcut::Reload => tab.is_some_and(|t| self.command(Command::Reload(t))),
            Shortcut::ReloadFresh => tab.is_some_and(|t| self.command(Command::ReloadFresh(t))),
            Shortcut::Back => tab.is_some_and(|t| self.command(Command::Back(t))),
            Shortcut::Forward => tab.is_some_and(|t| self.command(Command::Forward(t))),
            Shortcut::SelectTab(n) => {
                let snapshot = self.controller.snapshot();
                let index = if n >= 9 { snapshot.tabs.len().checked_sub(1) } else { Some(usize::from(n) - 1) };
                match index.and_then(|i| snapshot.tabs.get(i)) {
                    Some(tab) => self.command(Command::SelectTab(tab.id)),
                    None => false,
                }
            }
            Shortcut::Settings => {
                self.settings_open = true;
                true
            }
            Shortcut::DevTools => {
                if self.controller.capabilities().devtools {
                    self.command(Command::OpenDevTools);
                } else {
                    self.console_open = !self.console_open;
                }
                true
            }
            Shortcut::ZoomIn => self.zoom_step(true),
            Shortcut::ZoomOut => self.zoom_step(false),
            Shortcut::ZoomReset => self.set_zoom(1.0),
            Shortcut::Find => {
                self.find.get_or_insert_with(find::Find::default);
                self.editing = false;
                self.page_focus = false;
                self.refresh_find();
                true
            }
            Shortcut::NextWorkspace => self.cycle_workspace(true),
            Shortcut::ToggleSidebar => self.toggle_sidebar(),
            Shortcut::MoveTabUp => self.step_tab(-1),
            Shortcut::MoveTabDown => self.step_tab(1),
            Shortcut::PreviousWorkspace => self.cycle_workspace(false),
            Shortcut::Fullscreen => {
                let on = !self.fullscreen;
                self.requests.push(Request::Fullscreen(on));
                true
            }
            Shortcut::NewWorkspace => {
                self.command(Command::CreateWorkspace { name: String::new() });
                true
            }
            Shortcut::RenameWorkspace => {
                let workspace = self.controller.snapshot().workspace;
                self.start_rename(RenameTarget::Workspace(workspace));
                true
            }
        }
    }

    fn shortcut(&mut self, key: KeyCode, ctrl: bool, shift: bool, alt: bool) -> bool {
        let mods = Mods { ctrl, shift, alt };
        if let Some(shortcut) = shortcut_key(key).and_then(|k| shortcuts::shortcut(k, mods)) {
            return self.perform(shortcut);
        }
        let tab = self.selected();
        match key {
            KeyCode::Escape => tab.is_some_and(|t| self.command(Command::Stop(t))),
            KeyCode::Up => self.scroll_by(-WHEEL_STEP),
            KeyCode::Down => self.scroll_by(WHEEL_STEP),
            KeyCode::PageUp => self.scroll_by(-self.page.h * 0.9),
            KeyCode::PageDown | KeyCode::Space => self.scroll_by(self.page.h * 0.9),
            KeyCode::Home => self.scroll_by(f32::MIN),
            KeyCode::End => self.scroll_by(f32::MAX),
            _ => false,
        }
    }

    /// Keys and text for the find bar. `None` lets the event fall through.
    fn find_event(&mut self, event: &WindowEvent) -> Option<bool> {
        if let WindowEvent::KeyInput { key: KeyCode::Escape, pressed: true, .. } = event {
            self.find = None;
            return Some(true);
        }
        if let WindowEvent::KeyInput { key: KeyCode::Enter, pressed: true, modifiers } = event {
            return Some(self.step_find(modifiers.shift));
        }
        let find = self.find.as_mut()?;
        match find.input.event(event)? {
            Edit::Changed => {
                self.refresh_find();
                Some(self.goto_find(0))
            }
            Edit::Submit => Some(self.step_find(false)),
            Edit::Cancel => {
                self.find = None;
                Some(true)
            }
            Edit::Quiet => Some(false),
        }
    }

    /// The zoom factor of `tab`'s page: 1 without an engine or a tab.
    fn zoom_of(&self, tab: Option<TabId>) -> f32 {
        #[cfg(feature = "celeris")]
        if let (Some(surfaces), Some(tab)) = (&self.surfaces, tab) {
            return surfaces.zoom(tab);
        }
        let _ = tab;
        1.0
    }

    /// Sets the selected page's zoom factor.
    fn set_zoom(&mut self, factor: f32) -> bool {
        if self.selected().is_none() {
            return false;
        }
        let changed = self.command(Command::PageZoom { factor });
        let zooms = self.controller.site_zooms().clone();
        self.registry.borrow_mut().set_site_zooms(zooms);
        changed
    }

    /// Steps the selected page's zoom to the next (or previous) stop.
    fn zoom_step(&mut self, up: bool) -> bool {
        let Some(tab) = self.selected() else { return false };
        let current = self.zoom_of(Some(tab));
        let next = if up {
            ZOOM_STEPS.iter().copied().find(|step| *step > current + 0.001)
        } else {
            ZOOM_STEPS.iter().rev().copied().find(|step| *step < current - 0.001)
        };
        next.is_some_and(|factor| self.set_zoom(factor))
    }

    /// Recomputes the find matches on the selected page's frame.
    fn refresh_find(&mut self) {
        #[cfg(feature = "celeris")]
        {
            let tab = self.selected();
            let frame = tab.and_then(|t| self.surfaces.as_ref()?.frame(t));
            let family = self.lang.font_family();
            let Some(find) = self.find.as_mut() else { return };
            find.matches = frame
                .map(|frame| {
                    let runs = frame.items().iter().filter_map(|item| match item {
                        celeris::rendering::DisplayItem::Text { content, x, y, style, .. } => {
                            Some((content.as_str(), *x, *y, style.size))
                        }
                        _ => None,
                    });
                    find::find_matches(runs, &find.input.text, family)
                })
                .unwrap_or_default();
            find.current = 0;
        }
    }

    /// Moves to the next (or previous) match, wrapping around.
    fn step_find(&mut self, back: bool) -> bool {
        let Some(find) = self.find.as_mut() else { return false };
        let n = find.matches.len();
        if n == 0 {
            return true;
        }
        find.current = if back { (find.current + n - 1) % n } else { (find.current + 1) % n };
        let index = find.current;
        self.goto_find(index)
    }

    /// Scrolls the selected page so match `index` sits a third down the page.
    fn goto_find(&mut self, index: usize) -> bool {
        let Some(m) = self.find.as_ref().and_then(|f| f.matches.get(index).copied()) else {
            return true;
        };
        let Some(tab) = self.selected() else { return false };
        let dy = (m.y - self.page.h / 3.0) - self.scroll_of(tab);
        self.command(Command::PageScroll { dy })
    }

    /// Does a caption button: minimise, maximise or restore, or close (through the app's own close).
    fn caption_pressed(&mut self, caption: view::Caption) -> bool {
        let Some(window) = self.window.clone() else { return false };
        match caption {
            view::Caption::Minimize => {
                let _ = window.minimize();
            }
            view::Caption::Maximize => self.toggle_maximized(),
            view::Caption::Close => window.request_close(),
        }
        true
    }

    fn toggle_maximized(&mut self) {
        if let Some(window) = &self.window {
            let _ = window.set_maximized(!window.is_maximized());
        }
    }

    /// Collapses the sidebar to its icons, or opens it again, and remembers that.
    fn toggle_sidebar(&mut self) -> bool {
        self.registry.borrow_mut().change_settings(|s| s.sidebar_collapsed = !s.sidebar_collapsed);
        true
    }

    /// Moves the selected tab one place up (-1) or down (1) in its workspace.
    fn step_tab(&mut self, delta: isize) -> bool {
        let snapshot = self.controller.snapshot();
        let Some(tab) = snapshot.selected else { return false };
        let Some(at) = snapshot.tabs.iter().position(|t| t.id == tab) else { return false };
        let Some(to) = at.checked_add_signed(delta) else { return false };
        self.command(Command::MoveTab { tab, index: to })
    }

    /// Whether the pointer is on the sidebar\'s right edge, where it can be dragged.
    fn at_sidebar_edge(&self) -> bool {
        let sb = self.sidebar_w();
        !view::is_collapsed(sb) && (self.mouse.0 - sb).abs() <= 4.0 && self.mouse.1 >= 0.0
    }

    /// Sets the sidebar to the pointer\'s x, within its range, and saves it.
    fn drag_sidebar(&mut self, x: f32) {
        let width = x.round().clamp(crate::storage::settings::SIDEBAR_MIN as f32, crate::storage::settings::SIDEBAR_MAX as f32) as u32;
        self.registry.borrow_mut().change_settings(|s| s.sidebar_width = width);
    }

    /// The main menu, under the toolbar's menu button: tabs, history, downloads,
    /// find, zoom, theme, icons and the console.
    fn open_main_menu(&mut self) -> bool {
        let settings = self.registry.borrow().settings();
        let snapshot = self.controller.snapshot();
        let zoom = self.zoom_of(snapshot.selected);
        let lang = self.lang;
        let check = |on: bool| if on { menu::CHECK } else { "" };
        let separator = || (String::new(), MenuAction::Separator);
        let mut items = vec![
            (format!("{}\tCtrl+T", lang.text(Text::NewTab)), MenuAction::Run(Shortcut::NewTab)),
            (format!("{}\tCtrl+Shift+T", lang.text(Text::MenuReopen)), MenuAction::Run(Shortcut::ReopenClosedTab)),
            separator(),
            (lang.text(Text::MenuHistory).to_string(), MenuAction::SelectGroup),
        ];
        let visits = self.history.most_visited(snapshot.profile, 6);
        if visits.is_empty() {
            items.push((lang.text(Text::MenuNoHistory).to_string(), MenuAction::SelectDisabled));
        }
        for visit in visits {
            let title = if visit.title.is_empty() { visit.url.clone() } else { visit.title.clone() };
            items.push((title, MenuAction::Open(visit.url.clone())));
        }
        items.push(separator());
        let downloads: Vec<(u64, String)> = self.downloads.items().iter().take(4).map(|d| (d.id, d.name())).collect();
        if !downloads.is_empty() {
            items.push((lang.text(Text::MenuDownloads).to_string(), MenuAction::SelectGroup));
            for (id, name) in downloads {
                items.push((name, MenuAction::Download(id, DownloadAction::Open)));
            }
            items.push(separator());
        }
        items.push((format!("{}\tCtrl+F", lang.text(Text::FindPlaceholder)), MenuAction::Run(Shortcut::Find)));
        items.push(separator());
        items.push((format!("{} {:.0}%", lang.text(Text::MenuZoom), zoom * 100.0), MenuAction::SelectGroup));
        items.push((format!("{}\tCtrl++", lang.text(Text::MenuZoomIn)), MenuAction::Run(Shortcut::ZoomIn)));
        items.push((format!("{}\tCtrl+-", lang.text(Text::MenuZoomOut)), MenuAction::Run(Shortcut::ZoomOut)));
        items.push((format!("{}\tCtrl+0", lang.text(Text::ZoomReset)), MenuAction::Run(Shortcut::ZoomReset)));
        items.push(separator());
        items.push((lang.text(Text::ThemeGroup).to_string(), MenuAction::SelectGroup));
        for (choice, text) in [
            (ThemeChoice::System, Text::ThemeSystem),
            (ThemeChoice::Light, Text::ThemeLight),
            (ThemeChoice::Dark, Text::ThemeDark),
        ] {
            items.push((format!("{}{}", check(settings.theme == choice), lang.text(text)), MenuAction::SetTheme(choice)));
        }
        items.push((format!("{}{}", check(settings.show_icons), lang.text(Text::ShowSiteIcons)), MenuAction::ToggleSiteIcons));
        items.push(separator());
        items.push((format!("{}\tCtrl+,", lang.text(Text::MenuSettings)), MenuAction::Run(Shortcut::Settings)));
        items.push((format!("{}\tF12", lang.text(Text::MenuConsole)), MenuAction::Run(Shortcut::DevTools)));
        let button = view::layout(self.size, self.shown_now(), self.sidebar_w()).menu;
        self.menu = menu::Menu::anchored((button.right() - 216.0, button.bottom() + 6.0), items);
        self.anim.set(view::Anim::Menu, 0.0);
        true
    }

    /// Every control Tab reaches, in order, for the current page.
    fn focus_order(&mut self) -> Vec<Hit> {
        if let Some((_, controls)) = dock::controls(self.size) {
            // The cards' buttons first, then the dock's controls in the order they are laid out.
            let l = view::layout(self.size, self.shown_now(), self.sidebar_w());
            let mut order = Vec::new();
            if l.notice.is_some() {
                order.push(Hit::MemoryReload);
            }
            if l.console.is_some() {
                order.extend([Hit::ConsoleClear, Hit::ConsoleClose]);
            }
            order.extend(controls.iter().filter_map(|(c, _)| view::dock_hit(*c)));
            return order;
        }
        let snapshot = self.controller.snapshot();
        let mut order = vec![Hit::Back, Hit::Forward, Hit::Reload, Hit::Omnibox, Hit::Menu];
        match snapshot.selected_tab().map(|t| t.state.clone()) {
            Some(LoadState::Internal) => {
                let tiles = self.history.most_visited(snapshot.profile, 8).len();
                order.extend((0..tiles).map(Hit::Tile));
            }
            Some(LoadState::Failed(_) | LoadState::Crashed) => {
                order.extend([Hit::ErrorReload, Hit::ErrorBack, Hit::ErrorDetails]);
            }
            _ => {}
        }
        if snapshot.selected_tab().is_some_and(|t| t.stopped_for_memory) {
            order.push(Hit::MemoryReload);
        }
        let sb = self.sidebar_w();
        if line::active(sb) {
            if !self.downloads.items().is_empty() {
                order.push(Hit::Downloads);
            }
        } else {
            order.push(Hit::Sidebar);
            order.push(Hit::Profile);
        }
        order.push(Hit::NewTab);
        order.extend(snapshot.tabs.iter().map(|t| Hit::Tab(t.id)));
        order
    }

    /// Moves keyboard focus to the next (or previous) control, and keeps a tab row in view.
    fn move_focus(&mut self, forward: bool) -> bool {
        self.dock_hidden = false;
        let order = self.focus_order();
        if order.is_empty() {
            return false;
        }
        let len = order.len();
        let at = self.focus.and_then(|f| order.iter().position(|h| *h == f));
        let next = match (at, forward) {
            (None, true) => 0,
            (None, false) => len - 1,
            (Some(i), true) => (i + 1) % len,
            (Some(i), false) => (i + len - 1) % len,
        };
        let hit = order[next];
        self.editing = false;
        self.focus = Some(hit);
        if hit == Hit::Omnibox {
            self.focus_omnibox();
        }
        if let Hit::Tab(id) = hit {
            let snapshot = self.controller.snapshot();
            if let Some(i) = snapshot.tabs.iter().position(|t| t.id == id) {
                let sb = self.sidebar_w();
                let list = view::tab_list(self.size.1, self.downloads.items(), sb);
                let top = i as f32 * view::ROW;
                if top < self.tab_scroll {
                    self.tab_scroll = top;
                } else if top + view::ROW > self.tab_scroll + list.h {
                    self.tab_scroll = top + view::ROW - list.h;
                }
            }
        }
        true
    }

    /// Does what a click on `hit` does, for a control with keyboard focus.
    fn activate(&mut self, hit: Hit) -> bool {
        let snapshot = self.controller.snapshot();
        let tiles = self.history.most_visited(snapshot.profile, 8).len();
        let Some(area) = view::focus_area(hit, &snapshot, self.size, self.shown_now(), self.sidebar_w(), self.tab_scroll, self.downloads.items(), tiles) else {
            return false;
        };
        let saved = self.mouse;
        self.mouse = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        // A site is selected at once; a click would wait for a release that never comes here.
        let changed = match hit {
            Hit::Site(index) => self.select_site(&snapshot, index),
            _ => self.click(MouseButton::Left, aurea::Modifiers::default(), 1),
        };
        self.mouse = saved;
        self.tab_press = None;
        self.site_press = None;
        changed
    }

    /// The sidebar's width now: its saved width, or the icon strip when collapsed.
    /// Sets the dock's state for this frame or click: its layout, sites, downloads and scroll.
    pub(super) fn sync_dock(&mut self, snapshot: &Snapshot) {
        let settings = self.registry.borrow().settings();
        if settings.tabs != crate::storage::settings::TabLayout::Dock {
            dock::set_state(None);
            return;
        }
        let groups = dock_view::groups(snapshot);
        let sites = groups.len();
        if self.open_site.as_deref().is_some_and(|host| groups.iter().find(|g| g.host == host).is_none_or(|g| g.tabs.len() < 2)) {
            self.open_site = None;
        }
        let max = (sites.saturating_sub(1) as f32 * dock::CELL).max(0.0);
        self.site_scroll = self.site_scroll.clamp(0.0, max);
        if !snapshot.selected_tab().is_some_and(|t| t.stopped_for_memory) {
            self.notice_dismissed = None;
        }
        if !settings.hide_on_scroll {
            self.dock_hidden = false;
        }
        let (downloads, scroll, captions, hidden, page_scroll) = (!self.downloads.items().is_empty(), self.site_scroll, view::CAPTIONS, self.dock_hidden && settings.hide_on_scroll, self.page_scroll);
        let state = |shown| dock::State { settings, sites, downloads, scroll, captions, hidden, page_scroll, shown };
        let mut shown = self.shown_of(snapshot);
        dock::set_state(Some(state(shown)));
        // The find bar and an open site's panel share the room: when the bar cannot clear the
        // panel, the panel closes.
        if self.find.is_some()
            && let Some((frame, _)) = dock::controls(self.size)
            && let Some(open) = dock_view::pages(self.size, snapshot, self.open_site.as_deref())
        {
            let p = open.panel;
            let bar = view::find_area(frame.room, Some(p));
            if bar.x < p.right() && p.x < bar.right() && bar.y < p.bottom() && p.y < bar.bottom() {
                self.open_site = None;
                shown.panel = false;
                dock::set_state(Some(state(shown)));
            }
        }
    }

    /// The cards over the page for `snapshot`: the memory notice of a page stopped for memory,
    /// and the console when open.
    pub(super) fn shown_of(&self, snapshot: &Snapshot) -> dock::Shown {
        let notice = snapshot.selected_tab().is_some_and(|t| {
            let dismissed = self.notice_dismissed == Some(t.id);
            !dismissed && t.stopped_for_memory && matches!(t.state, LoadState::Loading | LoadState::Ready | LoadState::Unloaded)
        });
        dock::Shown { panel: self.open_site.is_some(), notice, console: self.console_open }
    }

    /// `shown_of` for the current snapshot.
    pub(super) fn shown_now(&self) -> dock::Shown {
        self.shown_of(&self.controller.snapshot())
    }

    /// The console panel's card, when it is open and shown.
    fn console_card(&self) -> Option<Area> {
        view::layout(self.size, self.shown_now(), self.sidebar_w()).console
    }

    /// A click on a site: its selected page, or its first, is shown; a site with more pages
    /// also opens its panel, and a second click closes it.
    fn select_site(&mut self, snapshot: &Snapshot, index: usize) -> bool {
        let groups = dock_view::groups(snapshot);
        let Some(group) = groups.get(index) else { return false };
        let tab = snapshot.selected.filter(|id| group.tabs.contains(id)).or_else(|| group.tabs.first().copied());
        let open = group.tabs.len() > 1 && self.open_site.as_deref() != Some(group.host.as_str());
        self.open_site = open.then(|| group.host.clone());
        self.page_scroll = 0.0;
        if let Some(tab) = tab {
            self.command(Command::SelectTab(tab));
        }
        true
    }

    /// The site cells' region under the pointer, with its direction and site count.
    fn sites_under_pointer(&self) -> Option<(Area, bool, usize)> {
        let st = dock::state()?;
        let (frame, controls) = dock::controls(self.size)?;
        let region = controls.iter().find(|(c, a)| matches!(c, dock::Control::Sites) && a.contains(self.mouse)).map(|(_, a)| *a)?;
        let vertical = if frame.fused { dock::is_vertical(st.settings.bar_edge) } else { dock::is_vertical(st.settings.sites_edge) };
        Some((region, vertical, st.sites))
    }

    /// The open site's panel and how far its pages can scroll.
    fn page_panel(&self) -> Option<(Area, f32)> {
        let snapshot = self.controller.snapshot();
        let open = dock_view::pages(self.size, &snapshot, self.open_site.as_deref())?;
        Some((open.panel, open.max))
    }

    /// Moves the open site's selection to its next or previous page, scrolling the panel to
    /// keep the new page's card in view.
    fn step_site_page(&mut self, forward: bool) -> bool {
        let snapshot = self.controller.snapshot();
        let groups = dock_view::groups(&snapshot);
        let Some(index) = self.open_site.as_deref().and_then(|host| groups.iter().position(|g| g.host == host)) else { return false };
        let group = &groups[index];
        let at = snapshot.selected.and_then(|id| group.tabs.iter().position(|t| *t == id)).unwrap_or(0);
        let n = group.tabs.len();
        let next = if forward { (at + 1) % n } else { (at + n - 1) % n };
        let tab = group.tabs[next];
        if let (Some(st), Some((frame, controls))) = (dock::state(), dock::controls(self.size))
            && let Some(cell) = controls.iter().find(|(c, _)| *c == dock::Control::Site(index)).map(|(_, a)| *a)
        {
            self.page_scroll = dock::reveal_page(&frame, st.settings.sites_edge, cell, n, next, self.page_scroll);
        }
        self.command(Command::SelectTab(tab))
    }

    pub fn sidebar_w(&self) -> f32 {
        let settings = self.registry.borrow().settings();
        if matches!(settings.tabs, crate::storage::settings::TabLayout::OneLine | crate::storage::settings::TabLayout::Dock) {
            0.0
        } else if settings.sidebar_collapsed {
            view::COLLAPSED
        } else {
            settings.sidebar_width as f32
        }
    }

    /// The suggestions for what is typed in the omnibox; none unless it is being edited.
    fn suggestion_rows(&mut self) -> Vec<Row> {
        if !self.editing || self.suggest_hidden || self.rename.is_some() {
            return Vec::new();
        }
        let snapshot = self.controller.snapshot();
        let query = self.omnibox.text.trim().to_string();
        // The new tab page shows only its field and tiles until something is typed.
        if query.is_empty() && snapshot.selected_tab().is_some_and(|t| t.state == LoadState::Internal) {
            return Vec::new();
        }
        let tabs: Vec<(TabId, String, String)> = snapshot
            .tabs
            .iter()
            .map(|t| (t.id, t.title.clone(), t.url.clone()))
            .collect();
        let visits = if query.is_empty() {
            self.history.most_visited(snapshot.profile, 8)
        } else {
            self.history.matching(snapshot.profile, &query, 16)
        };
        let commands: Vec<(Shortcut, String)> = suggest::COMMANDS
            .iter()
            .map(|s| (*s, self.lang.text(suggest::command_text(*s)).to_string()))
            .collect();
        suggest::rows(&query, &tabs, &visits, &commands)
    }

    /// Does what a suggestion row says. Returns whether to redraw.
    fn accept_suggestion(&mut self, row: Row) -> bool {
        self.suggest_highlight = None;
        match row.pick {
            Pick::Tab(id) => {
                self.editing = false;
                self.omnibox = TextInput::default();
                self.command(Command::SelectTab(id))
            }
            Pick::Visit(url) => {
                self.omnibox = TextInput::start(&url);
                self.submit_omnibox()
            }
            Pick::Command(shortcut) => {
                self.editing = false;
                self.omnibox = TextInput::default();
                self.perform(shortcut)
            }
            Pick::Search => self.submit_omnibox(),
        }
    }

    /// Typing in the omnibox. `None` lets the event fall through.
    fn omnibox_event(&mut self, event: &WindowEvent) -> Option<bool> {
        // Alt+Enter opens what is typed in a new tab, whatever row is highlighted.
        if let WindowEvent::KeyInput { key: KeyCode::Enter, pressed: true, modifiers } = event
            && modifiers.alt
            && self.omnibox.edit.preedit().is_empty()
        {
            let input = std::mem::take(&mut self.omnibox).text;
            self.editing = false;
            self.suggest_highlight = None;
            return Some(self.command(Command::OpenTab { input: Some(input) }));
        }
        // The suggestions take Up, Down, Enter (on a row) and Escape while they are open.
        if let WindowEvent::KeyInput { key, pressed: true, .. } = event
            && self.omnibox.edit.preedit().is_empty()
        {
            let rows = self.suggestion_rows();
            if !rows.is_empty() {
                match key {
                    KeyCode::Down => {
                        let at = self.suggest_highlight.unwrap_or(0);
                        self.suggest_highlight = Some((at + 1).min(rows.len() - 1));
                        return Some(true);
                    }
                    KeyCode::Up => {
                        self.suggest_highlight = Some(self.suggest_highlight.unwrap_or(0).saturating_sub(1));
                        return Some(true);
                    }
                    // Enter takes the highlighted row; the first row is highlighted from the start.
                    KeyCode::Enter => {
                        let row = rows[self.suggest_highlight.unwrap_or(0).min(rows.len() - 1)].clone();
                        return Some(self.accept_suggestion(row));
                    }
                    KeyCode::Escape => {
                        self.suggest_hidden = true;
                        self.suggest_highlight = None;
                        return Some(true);
                    }
                    _ => {}
                }
            }
        }
        match self.omnibox.event(event)? {
            Edit::Submit => Some(self.submit_omnibox() || true),
            Edit::Cancel => {
                self.editing = false;
                self.omnibox = TextInput::default();
                self.suggest_highlight = None;
                Some(true)
            }
            Edit::Changed => {
                self.suggest_hidden = false;
                self.suggest_highlight = None;
                Some(true)
            }
            Edit::Quiet => Some(false),
        }
    }

    /// Opens a field to rename `target`, filled with its current name.
    fn start_rename(&mut self, target: RenameTarget) {
        let current = match target {
            RenameTarget::Workspace(id) => self
                .controller
                .snapshot()
                .workspaces
                .iter()
                .find(|w| w.id == id)
                .map(|w| w.name.clone())
                .unwrap_or_default(),
            RenameTarget::Profile(id) => self
                .registry
                .borrow()
                .get(id)
                .map(|p| p.name.clone())
                .unwrap_or_default(),
        };
        self.editing = false;
        self.rename = Some(Rename {
            target,
            input: TextInput::start(&current),
        });
        self.command(Command::ReleaseFocus);
    }

    /// Typing in the rename field. `None` lets the event fall through.
    fn rename_event(&mut self, event: &WindowEvent) -> Option<bool> {
        let rename = self.rename.as_mut()?;
        match rename.input.event(event)? {
            Edit::Submit => {
                if let Some(rename) = self.rename.take() {
                    let name = rename.input.text.trim().to_string();
                    match rename.target {
                        RenameTarget::Workspace(workspace) => {
                            self.command(Command::RenameWorkspace { workspace, name });
                        }
                        RenameTarget::Profile(id) => {
                            self.registry.borrow_mut().rename(id, &name);
                        }
                    }
                }
                Some(true)
            }
            Edit::Cancel => {
                self.rename = None;
                Some(true)
            }
            Edit::Changed => Some(true),
            Edit::Quiet => Some(false),
        }
    }
}

#[cfg(test)]
impl Shell {
    /// A window over `session` with the fake engine and an in-memory registry.
    pub(super) fn for_test(session: crate::browser::session::Session, lang: Lang) -> (Self, crate::engine::fake::FakeLog) {
        let (engine, log) = crate::engine::fake::FakeEngine::new();
        let (_sink, events) = crate::engine::event_queue(8, None);
        let shell = Shell {
            controller: AppController::restore(Box::new(engine), session, Some(crate::browser::DEFAULT_PROFILE)),
            events,
            #[cfg(feature = "celeris")]
            surfaces: None,
            #[cfg(feature = "celeris")]
            thumbs: Default::default(),
            kind: WindowKind::Normal,
            registry: Rc::new(RefCell::new(Registry::in_memory())),
            lang,
            omnibox: TextInput::default(),
            editing: false,
            rename: None,
            page_press: None,
            pending_menu_at: None,
            find: None,
            page_focus: false,
            page_composing: false,
            page_key_text: None,
            ime_area: None,
            menu: None,
            select: None,
            requests: Vec::new(),
            fullscreen: false,
            console_open: false,
            cursor: aurea::CursorIcon::Default,
            anim: motion::Motion::new(),
            known_tabs: None,
            ghosts: Vec::new(),
            next_ghost: 0,
            console: HashMap::new(),
            console_scroll: 0.0,
            notice_dismissed: None,
            downloads: Default::default(),
            images: Default::default(),
            hits: Default::default(),
            mouse: (200.0, 200.0),
            size: (800.0, 600.0),
            page: Area::new(0.0, 80.0, 800.0, 520.0),
            page_hover: false,
            system_dark: false,
            page_dark: false,
            reduced_motion: false,
            tab_scroll: 0.0,
            site_scroll: 0.0,
            page_scroll: 0.0,
            open_site: None,
            settings_scroll: 0.0,
            dock_hidden: false,
            revealed: None,
            viewport_sent: None,
            writer: None,
            saved_revision: None,
            tip: None,
            damage: None,
            resizing: false,
            edge_press: None,
            focus: None,
            tab_press: None,
            site_press: None,
            window_press: None,
            details_open: false,
            settings_open: false,
            button_press: None,
            window: None,
            history: HistoryStore::new(false),
            suggest_highlight: None,
            suggest_hidden: false,
            icons: IconStore::new(false),
        };
        // Most tests exercise the sidebar; the dock has its own tests and sets its layout.
        shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::Sidebar);
        (shell, log)
    }
}

/// The shortcut key for an Aurea key code, if it is one.
/// The window cursor for a CSS cursor value. Cursors Aurea has no shape for
/// fall back to the arrow.
fn cursor_icon(css: &str) -> aurea::CursorIcon {
    use aurea::CursorIcon as I;
    match css {
        "pointer" => I::Pointer,
        "text" | "vertical-text" => I::Text,
        "crosshair" => I::Crosshair,
        "move" | "all-scroll" => I::Move,
        "ew-resize" | "col-resize" | "e-resize" | "w-resize" => I::ResizeHorizontal,
        "ns-resize" | "row-resize" | "n-resize" | "s-resize" => I::ResizeVertical,
        "nwse-resize" | "nw-resize" | "se-resize" => I::ResizeNwSe,
        "nesw-resize" | "ne-resize" | "sw-resize" => I::ResizeNeSw,
        "not-allowed" | "no-drop" => I::NotAllowed,
        "wait" | "progress" => I::Wait,
        _ => I::Default,
    }
}

/// Text fields take typed text in the page; the other controls are clicked.
fn is_text_control(kind: &celeris::rendering::ControlKind) -> bool {
    use celeris::rendering::ControlKind;
    matches!(kind, ControlKind::Text | ControlKind::Password | ControlKind::TextArea)
}

/// Whether a key press is one of the window's browser shortcuts.
/// `at` moved to the nearest point inside `area`.
fn clamp_to_area(area: Area, at: (f32, f32)) -> (f32, f32) {
    (at.0.clamp(area.x, area.right() - 1.0), at.1.clamp(area.y, area.bottom() - 1.0))
}

/// Zoom stops, from smallest to largest.
const ZOOM_STEPS: [f32; 13] = [0.5, 0.67, 0.75, 0.8, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 2.5, 3.0];

/// The engine's number for a mouse button: 0 primary, 1 middle, 2 secondary.
fn button_code(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        _ => None,
    }
}

fn is_browser_shortcut(key: KeyCode, modifiers: &aurea::Modifiers) -> bool {
    let mods = Mods { ctrl: modifiers.command(), shift: modifiers.shift, alt: modifiers.alt };
    shortcut_key(key).and_then(|k| shortcuts::shortcut(k, mods)).is_some()
}

/// The DOM key and code of an Aurea key, and whether it types a character
/// (whose text then also comes as a text event). Shift picks the US-layout
/// character of a symbol key. `None` for keys the page does not get.
fn page_key(key: KeyCode, shift: bool) -> Option<(String, String, bool)> {
    let letter = |c: char| {
        let shown = if shift { c.to_ascii_uppercase() } else { c };
        Some((shown.to_string(), format!("Key{}", c.to_ascii_uppercase()), true))
    };
    // A printable key with its US-layout character, shifted or not, and its base code.
    let symbol = |plain: &str, shifted: &str, code: &str| {
        let shown = if shift { shifted } else { plain };
        Some((shown.to_string(), code.to_string(), true))
    };
    let named = |name: &str| Some((name.to_string(), name.to_string(), false));
    match key {
        KeyCode::A => letter('a'),
        KeyCode::B => letter('b'),
        KeyCode::C => letter('c'),
        KeyCode::D => letter('d'),
        KeyCode::E => letter('e'),
        KeyCode::F => letter('f'),
        KeyCode::G => letter('g'),
        KeyCode::H => letter('h'),
        KeyCode::I => letter('i'),
        KeyCode::J => letter('j'),
        KeyCode::K => letter('k'),
        KeyCode::L => letter('l'),
        KeyCode::M => letter('m'),
        KeyCode::N => letter('n'),
        KeyCode::O => letter('o'),
        KeyCode::P => letter('p'),
        KeyCode::Q => letter('q'),
        KeyCode::R => letter('r'),
        KeyCode::S => letter('s'),
        KeyCode::T => letter('t'),
        KeyCode::U => letter('u'),
        KeyCode::V => letter('v'),
        KeyCode::W => letter('w'),
        KeyCode::X => letter('x'),
        KeyCode::Y => letter('y'),
        KeyCode::Z => letter('z'),
        KeyCode::Key0 => symbol("0", ")", "Digit0"),
        KeyCode::Key1 => symbol("1", "!", "Digit1"),
        KeyCode::Key2 => symbol("2", "@", "Digit2"),
        KeyCode::Key3 => symbol("3", "#", "Digit3"),
        KeyCode::Key4 => symbol("4", "$", "Digit4"),
        KeyCode::Key5 => symbol("5", "%", "Digit5"),
        KeyCode::Key6 => symbol("6", "^", "Digit6"),
        KeyCode::Key7 => symbol("7", "&", "Digit7"),
        KeyCode::Key8 => symbol("8", "*", "Digit8"),
        KeyCode::Key9 => symbol("9", "(", "Digit9"),
        KeyCode::Space => Some((" ".to_string(), "Space".to_string(), true)),
        KeyCode::Minus => symbol("-", "_", "Minus"),
        KeyCode::Equals => symbol("=", "+", "Equal"),
        KeyCode::LeftBracket => symbol("[", "{", "BracketLeft"),
        KeyCode::RightBracket => symbol("]", "}", "BracketRight"),
        KeyCode::Backslash => symbol("\\", "|", "Backslash"),
        KeyCode::Semicolon => symbol(";", ":", "Semicolon"),
        KeyCode::Apostrophe => symbol("'", "\"", "Quote"),
        KeyCode::Grave => symbol("`", "~", "Backquote"),
        KeyCode::Comma => symbol(",", "<", "Comma"),
        KeyCode::Period => symbol(".", ">", "Period"),
        KeyCode::Slash => symbol("/", "?", "Slash"),
        KeyCode::Enter => named("Enter"),
        KeyCode::Escape => named("Escape"),
        KeyCode::Tab => named("Tab"),
        KeyCode::Backspace => named("Backspace"),
        KeyCode::Delete => named("Delete"),
        KeyCode::Insert => named("Insert"),
        KeyCode::Home => named("Home"),
        KeyCode::End => named("End"),
        KeyCode::PageUp => named("PageUp"),
        KeyCode::PageDown => named("PageDown"),
        KeyCode::Up => Some(("ArrowUp".to_string(), "ArrowUp".to_string(), false)),
        KeyCode::Down => Some(("ArrowDown".to_string(), "ArrowDown".to_string(), false)),
        KeyCode::Left => Some(("ArrowLeft".to_string(), "ArrowLeft".to_string(), false)),
        KeyCode::Right => Some(("ArrowRight".to_string(), "ArrowRight".to_string(), false)),
        KeyCode::F1 => named("F1"),
        KeyCode::F2 => named("F2"),
        KeyCode::F3 => named("F3"),
        KeyCode::F4 => named("F4"),
        KeyCode::F5 => named("F5"),
        KeyCode::F6 => named("F6"),
        KeyCode::F7 => named("F7"),
        KeyCode::F8 => named("F8"),
        KeyCode::F9 => named("F9"),
        KeyCode::F10 => named("F10"),
        KeyCode::F11 => named("F11"),
        KeyCode::F12 => named("F12"),
        KeyCode::Shift => Some(("Shift".to_string(), "ShiftLeft".to_string(), false)),
        KeyCode::Control => Some(("Control".to_string(), "ControlLeft".to_string(), false)),
        KeyCode::Alt => Some(("Alt".to_string(), "AltLeft".to_string(), false)),
        KeyCode::Meta => Some(("Meta".to_string(), "MetaLeft".to_string(), false)),
        _ => None,
    }
}

fn shortcut_key(key: KeyCode) -> Option<Key> {
    Some(match key {
        KeyCode::T => Key::T,
        KeyCode::W => Key::W,
        KeyCode::L => Key::L,
        KeyCode::R => Key::R,
        KeyCode::Equals => Key::Equals,
        KeyCode::Minus => Key::Minus,
        KeyCode::Key0 => Key::Zero,
        KeyCode::F => Key::F,
        KeyCode::Tab => Key::Tab,
        KeyCode::F5 => Key::F5,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::F11 => Key::F11,
        KeyCode::F12 => Key::F12,
        KeyCode::B => Key::B,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::K => Key::K,
        KeyCode::D => Key::D,
        KeyCode::F6 => Key::F6,
        KeyCode::Comma => Key::Comma,
        KeyCode::Key1 => Key::Num(1),
        KeyCode::Key2 => Key::Num(2),
        KeyCode::Key3 => Key::Num(3),
        KeyCode::Key4 => Key::Num(4),
        KeyCode::Key5 => Key::Num(5),
        KeyCode::Key6 => Key::Num(6),
        KeyCode::Key7 => Key::Num(7),
        KeyCode::Key8 => Key::Num(8),
        KeyCode::Key9 => Key::Num(9),
        _ => return None,
    })
}

/// The Aurea key code for a shortcut key.
fn aurea_key(key: Key) -> KeyCode {
    match key {
        Key::T => KeyCode::T,
        Key::W => KeyCode::W,
        Key::L => KeyCode::L,
        Key::R => KeyCode::R,
        Key::Equals => KeyCode::Equals,
        Key::Minus => KeyCode::Minus,
        Key::Zero => KeyCode::Key0,
        Key::F => KeyCode::F,
        Key::Tab => KeyCode::Tab,
        Key::F5 => KeyCode::F5,
        Key::Left => KeyCode::Left,
        Key::Right => KeyCode::Right,
        Key::F11 => KeyCode::F11,
        Key::F12 => KeyCode::F12,
        Key::B => KeyCode::B,
        Key::K => KeyCode::K,
        Key::D => KeyCode::D,
        Key::F6 => KeyCode::F6,
        Key::Comma => KeyCode::Comma,
        Key::Num(n) => match n {
            1 => KeyCode::Key1,
            2 => KeyCode::Key2,
            3 => KeyCode::Key3,
            4 => KeyCode::Key4,
            5 => KeyCode::Key5,
            6 => KeyCode::Key6,
            7 => KeyCode::Key7,
            8 => KeyCode::Key8,
            _ => KeyCode::Key9,
        },
        Key::Up => KeyCode::Up,
        Key::Down => KeyCode::Down,
    }
}

/// Keeps the browser's shortcuts from a focused page. Ctrl is Command on
/// macOS. WebView2 pages are separate processes and forward their own.
fn claim_shortcuts(window: &Window) {
    let keys: Vec<_> = shortcuts::all()
        .into_iter()
        .map(|(key, mods)| {
            let command = mods.ctrl;
            let modifiers = aurea::Modifiers {
                shift: mods.shift,
                alt: mods.alt,
                ctrl: command && !cfg!(target_os = "macos"),
                meta: command && cfg!(target_os = "macos"),
            };
            (aurea_key(key), modifiers)
        })
        .collect();
    if let Err(e) = window.set_shortcuts(&keys) {
        log::warn!(target: "ui", "window shortcuts unavailable: {e}");
    }
}

/// The font family pages Rune paints itself are drawn in, for the language
/// in use. Engines that lay text out for Rune measure with it.
pub fn page_font_family() -> &'static str {
    Lang::detect().font_family()
}

/// Opens the default profile's window, `open` in a new tab, and runs until
/// the last window closes.
pub fn run(factory: EngineFactory, open: Option<String>) -> AureaResult<()> {
    let registry = crate::storage::registry::Registry::open(crate::paths::registry_db());
    let app = App::new(factory, registry);
    let first = app.open_window(WindowKind::Normal, open)?;
    first.run()
}

#[cfg(test)]
mod page_key_tests {
    use super::*;

    fn mapped(key: KeyCode, shift: bool) -> (String, String, bool) {
        page_key(key, shift).expect("the key is mapped")
    }

    #[test]
    fn named_keys_use_their_dom_names() {
        assert_eq!(mapped(KeyCode::Enter, false), ("Enter".into(), "Enter".into(), false));
        assert_eq!(mapped(KeyCode::Tab, false), ("Tab".into(), "Tab".into(), false));
        assert_eq!(mapped(KeyCode::Backspace, false), ("Backspace".into(), "Backspace".into(), false));
        assert_eq!(mapped(KeyCode::Delete, false), ("Delete".into(), "Delete".into(), false));
        assert_eq!(mapped(KeyCode::Escape, false), ("Escape".into(), "Escape".into(), false));
        assert_eq!(mapped(KeyCode::F5, false), ("F5".into(), "F5".into(), false));
    }

    #[test]
    fn arrows_are_arrow_keys() {
        assert_eq!(mapped(KeyCode::Up, false), ("ArrowUp".into(), "ArrowUp".into(), false));
        assert_eq!(mapped(KeyCode::Down, false), ("ArrowDown".into(), "ArrowDown".into(), false));
        assert_eq!(mapped(KeyCode::Left, false), ("ArrowLeft".into(), "ArrowLeft".into(), false));
        assert_eq!(mapped(KeyCode::Right, false), ("ArrowRight".into(), "ArrowRight".into(), false));
        assert_eq!(mapped(KeyCode::PageDown, false).0, "PageDown");
    }

    #[test]
    fn letters_follow_shift_and_keep_their_code() {
        assert_eq!(mapped(KeyCode::A, false), ("a".into(), "KeyA".into(), true));
        assert_eq!(mapped(KeyCode::A, true), ("A".into(), "KeyA".into(), true));
        assert_eq!(mapped(KeyCode::Z, false).0, "z");
    }

    #[test]
    fn digits_and_space_are_printable() {
        assert_eq!(mapped(KeyCode::Key7, false), ("7".into(), "Digit7".into(), true));
        assert_eq!(mapped(KeyCode::Space, false), (" ".into(), "Space".into(), true));
        assert_eq!(mapped(KeyCode::Space, true), (" ".into(), "Space".into(), true));
    }

    #[test]
    fn shifted_symbols_are_keys_with_their_shifted_character() {
        // The page gets the character Shift makes, with the key's base code.
        assert_eq!(mapped(KeyCode::Key1, true), ("!".into(), "Digit1".into(), true));
        assert_eq!(mapped(KeyCode::Minus, true), ("_".into(), "Minus".into(), true));
        assert_eq!(mapped(KeyCode::Slash, true), ("?".into(), "Slash".into(), true));
        assert_eq!(mapped(KeyCode::Minus, false), ("-".into(), "Minus".into(), true));
        assert_eq!(mapped(KeyCode::Slash, false), ("/".into(), "Slash".into(), true));
    }

    #[test]
    fn unmapped_keys_fall_through() {
        assert_eq!(page_key(KeyCode::Unknown(999), false), None);
    }

    #[test]
    fn browser_shortcuts_are_not_page_keys() {
        // Ctrl and Command both count as the shortcut modifier, depending on the platform.
        let ctrl = aurea::Modifiers { ctrl: true, meta: true, ..Default::default() };
        assert!(is_browser_shortcut(KeyCode::L, &ctrl));
        assert!(is_browser_shortcut(KeyCode::T, &ctrl));
        assert!(!is_browser_shortcut(KeyCode::A, &ctrl));
        assert!(!is_browser_shortcut(KeyCode::L, &aurea::Modifiers::default()));
    }
}

#[cfg(test)]
mod pointer_tests {
    use super::*;

    fn key(key: KeyCode) -> WindowEvent {
        WindowEvent::KeyInput { key, pressed: true, modifiers: aurea::Modifiers::default() }
    }

    fn press_at(x: f32, y: f32) -> WindowEvent {
        WindowEvent::MouseButton {
            button: MouseButton::Left,
            pressed: true,
            modifiers: aurea::Modifiers::default(),
            x: f64::from(x),
            y: f64::from(y),
            click_count: 1,
            pointer: aurea::window::PointerKind::Mouse,
            time: std::time::Duration::ZERO,
        }
    }

    fn plain(labels: &[&str]) -> Vec<crate::engine::SelectOption> {
        labels
            .iter()
            .map(|label| crate::engine::SelectOption { label: label.to_string(), disabled: false, group: None })
            .collect()
    }

    /// A shell with a select popup of three options open on its selected tab.
    fn with_select(highlight: usize) -> (Shell, crate::engine::fake::FakeLog, TabId) {
        let (mut shell, log) = shell();
        shell.size = (1280.0, 820.0);
        let tab = shell.selected().expect("a tab is selected");
        assert!(shell.open_select_popup(tab, plain(&["apple", "banana", "cherry"]), highlight, [0.0, 0.0, 120.0, 24.0]));
        (shell, log, tab)
    }

    #[test]
    fn disabled_options_are_skipped_and_groups_get_a_heading() {
        let (mut shell, log) = shell();
        shell.size = (1280.0, 820.0);
        let tab = shell.selected().expect("a tab is selected");
        let option = |label: &str, disabled: bool, group: Option<&str>| crate::engine::SelectOption {
            label: label.into(),
            disabled,
            group: group.map(String::from),
        };
        let options = vec![
            option("apple", false, Some("Fruit")),
            option("banana", true, Some("Fruit")),
            option("cherry", false, None),
        ];
        assert!(shell.open_select_popup(tab, options, 0, [0.0, 0.0, 120.0, 24.0]));
        let menu = shell.menu.as_ref().unwrap();
        assert_eq!(menu.labels(), vec!["Fruit", "apple", "banana", "cherry"]);
        assert!(menu.is_inert(0) && menu.is_inert(2) && !menu.is_inert(1) && !menu.is_inert(3));
        assert_eq!(menu.highlight(), Some(1));
        // Down skips the disabled banana.
        shell.event(&key(KeyCode::Down));
        assert_eq!(shell.menu.as_ref().unwrap().highlight(), Some(3));
        // A click on the disabled row changes nothing and keeps the popup open.
        let (x, y) = shell.menu.as_ref().unwrap().item_center(shell.size, 2);
        shell.event(&press_at(x, y));
        assert!(shell.menu.is_some());
        assert!(chosen(&log).is_empty());
    }

    fn chosen(log: &crate::engine::fake::FakeLog) -> Vec<usize> {
        log.take()
            .into_iter()
            .filter_map(|c| match c {
                crate::engine::EngineCommand::PageSelectChoose { index, .. } => Some(index),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_select_popup_lists_its_options_with_the_current_one_highlighted() {
        let (shell, _log, _tab) = with_select(1);
        assert_eq!(shell.menu.as_ref().unwrap().labels(), vec!["apple", "banana", "cherry"]);
        assert_eq!(shell.menu.as_ref().unwrap().highlight(), Some(1));
    }

    #[test]
    fn arrows_move_the_highlight_and_enter_chooses_it() {
        let (mut shell, log, _tab) = with_select(0);
        shell.event(&key(KeyCode::Down));
        shell.event(&key(KeyCode::Down));
        assert_eq!(shell.menu.as_ref().unwrap().highlight(), Some(2));
        shell.event(&key(KeyCode::Enter));
        assert!(shell.menu.is_none() && shell.select.is_none());
        assert_eq!(chosen(&log), vec![2]);
    }

    #[test]
    fn typing_jumps_to_the_first_option_starting_with_it() {
        let (mut shell, _log, _tab) = with_select(0);
        shell.event(&WindowEvent::TextInput { text: "c".into() });
        assert_eq!(shell.menu.as_ref().unwrap().highlight(), Some(2));
    }

    #[test]
    fn escape_closes_the_popup_without_choosing() {
        let (mut shell, log, _tab) = with_select(0);
        shell.event(&key(KeyCode::Escape));
        assert!(shell.menu.is_none() && shell.select.is_none());
        assert!(chosen(&log).is_empty());
    }

    #[test]
    fn a_click_on_an_option_chooses_it() {
        let (mut shell, log, _tab) = with_select(0);
        let (x, y) = shell.menu.as_ref().unwrap().item_center(shell.size, 1);
        shell.event(&press_at(x, y));
        assert_eq!(chosen(&log), vec![1]);
    }

    #[test]
    fn losing_the_window_closes_the_popup() {
        let (mut shell, _log, _tab) = with_select(0);
        shell.event(&WindowEvent::Unfocused);
        assert!(shell.menu.is_none() && shell.select.is_none());
    }

    #[test]
    fn switching_tabs_closes_the_popup() {
        let (mut shell, _log, _tab) = with_select(0);
        shell.command(Command::OpenTab { input: None });
        assert!(shell.menu.is_none() && shell.select.is_none());
    }

    #[test]
    fn type_to_find_starts_over_after_a_second_without_typing() {
        let (mut shell, _log, _tab) = with_select(0);
        let start = std::time::Instant::now();
        let select = shell.select.as_mut().unwrap();
        select.push_typed("b", start);
        select.push_typed("a", start + std::time::Duration::from_millis(400));
        assert_eq!(select.typed, "ba");
        select.push_typed("c", start + std::time::Duration::from_millis(1800));
        assert_eq!(select.typed, "c");
    }

    #[test]
    fn a_click_outside_closes_the_popup_without_choosing() {
        let (mut shell, log, _tab) = with_select(0);
        shell.event(&press_at(1270.0, 815.0));
        assert!(shell.menu.is_none() && shell.select.is_none());
        assert!(chosen(&log).is_empty());
    }


    #[test]
    fn a_drag_point_outside_the_page_is_clamped_to_its_edge() {
        let page = Area::new(0.0, 80.0, 800.0, 520.0);
        assert_eq!(clamp_to_area(page, (400.0, 300.0)), (400.0, 300.0));
        assert_eq!(clamp_to_area(page, (-30.0, 50.0)), (0.0, 80.0));
        assert_eq!(clamp_to_area(page, (900.0, 700.0)), (799.0, 599.0));
    }

    fn shell() -> (Shell, crate::engine::fake::FakeLog) {
        Shell::for_test(crate::browser::session::Session::default(), Lang::En)
    }


    #[test]
    fn zoom_in_steps_to_the_next_stop() {
        let (mut shell, log) = shell();
        assert!(shell.perform(Shortcut::ZoomIn));
        let zoomed = log
            .take()
            .into_iter()
            .any(|c| matches!(c, crate::engine::EngineCommand::PageZoom { factor, .. } if (factor - 1.1).abs() < 0.001));
        assert!(zoomed);
    }
    #[test]
    fn right_click_on_the_page_asks_the_page_and_opens_no_menu_yet() {
        let (mut shell, log) = shell();
        let before = shell.controller.snapshot().tabs.len();
        let redraw = shell.click(MouseButton::Right, aurea::Modifiers::default(), 1);
        assert!(!redraw);
        assert!(shell.menu.is_none());
        assert!(!shell.page_focus);
        // The tab has no view here, so the engine hears nothing; the press is still tracked.
        assert_eq!(shell.page_press, Some(2));
        assert!(shell.pending_menu_at.is_some());
        let _ = log.take();
        assert_eq!(shell.controller.snapshot().tabs.len(), before);
    }

    #[test]
    fn a_page_context_menu_the_page_prevented_is_not_shown() {
        let (mut shell, _log) = shell();
        let tab = shell.selected().expect("a tab is selected");
        shell.pending_menu_at = Some((100.0, 100.0));
        assert!(!shell.context_menu_answer(tab, true, Some("https://example.com/".into()), String::new(), false));
        assert!(shell.menu.is_none());
    }

    #[test]
    fn a_page_context_menu_on_a_link_offers_link_actions() {
        let (mut shell, _log) = shell();
        let tab = shell.selected().expect("a tab is selected");
        shell.pending_menu_at = Some((100.0, 100.0));
        assert!(shell.context_menu_answer(tab, false, Some("https://example.com/x".into()), String::new(), false));
        let labels = shell.menu.as_ref().expect("the menu opens").labels();
        assert_eq!(labels.len(), 3);
        assert_eq!(labels[2], "Copy link address");
    }

    #[test]
    fn a_page_context_menu_over_selected_text_offers_copy_and_search_first() {
        let (mut shell, _log) = shell();
        shell.open_page_menu((100.0, 100.0), None, None, Some("rust borrow".into()), false);
        let labels = shell.menu.as_ref().expect("the menu opens").labels();
        assert_eq!(labels[0], "Copy");
        assert_eq!(labels[1], "Search for \"rust borrow\"");
    }

    #[test]
    fn a_long_selection_is_shortened_in_the_search_label() {
        let (mut shell, _log) = shell();
        let long = "x".repeat(80);
        shell.open_page_menu((100.0, 100.0), None, None, Some(long), false);
        let labels = shell.menu.as_ref().expect("the menu opens").labels();
        assert!(labels[1].chars().count() < 60, "the label stays short: {}", labels[1]);
    }

    #[test]
    fn a_page_field_menu_offers_the_editing_commands_in_english_and_korean() {
        let (mut shell, _log) = shell();
        shell.open_page_menu((100.0, 100.0), None, None, None, true);
        let labels: Vec<String> = shell.menu.as_ref().expect("the menu opens").labels().into_iter().filter(|l| !l.is_empty()).map(str::to_string).collect();
        assert_eq!(labels, ["Undo", "Redo", "Cut", "Copy", "Paste", "Select all"]);
        shell.lang = Lang::Ko;
        shell.open_page_menu((100.0, 100.0), None, None, None, true);
        let labels: Vec<String> = shell.menu.as_ref().expect("the menu opens").labels().into_iter().filter(|l| !l.is_empty()).map(str::to_string).collect();
        assert_eq!(labels, ["실행 취소", "다시 실행", "잘라내기", "복사", "붙여넣기", "모두 선택"]);
    }

    #[test]
    fn a_page_context_menu_on_an_image_offers_the_image_first() {
        let (mut shell, _log) = shell();
        shell.open_page_menu((100.0, 100.0), None, Some("https://img.example/a.png".into()), None, false);
        let labels = shell.menu.as_ref().expect("the menu opens").labels();
        assert_eq!(labels[0], "Open image in new tab");
        assert_eq!(labels[1], "Copy image address");
        assert!(labels.contains(&"Reload"), "the page's own entries follow");
    }

    #[test]
    fn a_page_context_menu_elsewhere_offers_navigation_and_zoom() {
        let (mut shell, _log) = shell();
        let tab = shell.selected().expect("a tab is selected");
        assert!(shell.context_menu_answer(tab, false, None, String::new(), false));
        let labels = shell.menu.as_ref().expect("the menu opens").labels();
        assert_eq!(labels, vec!["Reload", "Reset zoom"]);
    }
}

/// A Ctrl chord for the page, sent as the keyboard sends it: the editing commands of a text field menu.
fn page_chord(key: &str, code: &str, shift: bool) -> Command {
    Command::PageKey {
        key: key.to_string(),
        code: code.to_string(),
        modifiers: crate::engine::KeyModifiers { alt: false, ctrl: true, meta: false, shift },
        pressed: true,
    }
}

/// A selection as a menu label: its words joined by single spaces, the first 32 characters and an ellipsis.
fn short_label(text: &str) -> String {
    const MAX: usize = 32;
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = words.chars().take(MAX).collect();
    if words.chars().count() > MAX {
        out.push('\u{2026}');
    }
    out
}

/// Whether the selected tab shows the new tab page.
fn snapshot_is_new_tab(shell: &Shell) -> bool {
    shell.controller.snapshot().selected_tab().is_some_and(|t| t.state == LoadState::Internal)
}

/// Pointer travel, in pixels, before a press becomes a drag: a window, a tab or a sidebar edge.
pub(super) const DRAG_START: f32 = 4.0;

/// A tab pressed on: whether it has moved far enough to count as a drag.
#[derive(Clone, Copy, Debug)]
struct TabPress {
    tab: TabId,
    origin: (f32, f32),
    active: bool,
}

/// A press on a dock site: a click selects it, a drag moves it to another site's place.
#[derive(Clone, Copy)]
struct SitePress {
    site: usize,
    origin: (f32, f32),
    active: bool,
}

/// What a link opens as when it is clicked with the modifiers held: Ctrl (or Command) in a
/// background tab, Shift alone in a new tab, and nothing for a plain click.
pub(super) fn modified_click_command(ctrl: bool, shift: bool, url: String) -> Option<Command> {
    match (ctrl, shift) {
        (true, _) => Some(Command::OpenBackgroundTab { url }),
        (false, true) => Some(Command::OpenTab { input: Some(url) }),
        (false, false) => None,
    }
}

#[cfg(test)]
mod keyboard_tests {
    use super::*;

    fn press(key: KeyCode, shift: bool) -> WindowEvent {
        WindowEvent::KeyInput {
            key,
            pressed: true,
            modifiers: aurea::Modifiers { shift, ..Default::default() },
        }
    }

    #[test]
    fn tab_walks_the_toolbar_and_enter_presses_the_focused_control() {
        let (mut shell, _log) = Shell::for_test(Default::default(), Lang::En);
        shell.editing = false;
        shell.event(&press(KeyCode::Tab, false));
        assert_eq!(shell.focus, Some(Hit::Back));
        shell.event(&press(KeyCode::Tab, false));
        assert_eq!(shell.focus, Some(Hit::Forward));
        shell.event(&press(KeyCode::Tab, true));
        assert_eq!(shell.focus, Some(Hit::Back));
        // Tab past the omnibox: it starts editing, and the next Tab leaves it.
        shell.focus = Some(Hit::Reload);
        shell.event(&press(KeyCode::Tab, false));
        assert_eq!(shell.focus, Some(Hit::Omnibox));
        assert!(shell.editing);
        shell.event(&press(KeyCode::Tab, false));
        assert_eq!(shell.focus, Some(Hit::Menu));
        assert!(!shell.editing);
        // Enter on the menu button opens the main menu.
        shell.event(&press(KeyCode::Enter, false));
        assert!(shell.menu.is_some());
        assert_eq!(shell.focus, None);
    }

    #[test]
    fn escape_drops_focus() {
        let (mut shell, _log) = Shell::for_test(Default::default(), Lang::En);
        shell.editing = false;
        shell.event(&press(KeyCode::Tab, false));
        shell.event(&press(KeyCode::Escape, false));
        assert_eq!(shell.focus, None);
    }
}

#[cfg(test)]
mod interaction_tests {
    use super::*;
    use crate::browser::session::{Session, TabRecord, WorkspaceRecord};
    use crate::browser::DEFAULT_PROFILE;

    const WINDOW: (f32, f32) = (1280.0, 820.0);

    /// A window with `count` tabs, the first selected.
    fn shell(count: usize) -> Shell {
        let tabs = (0..count)
            .map(|i| TabRecord { url: format!("https://t{i}.example/"), title: format!("Tab {i}"), pinned: false })
            .collect();
        let session = Session {
            workspaces: vec![WorkspaceRecord { name: String::new(), profile: Some(DEFAULT_PROFILE), tabs, selected: Some(0) }],
            current: 0,
        };
        let (mut shell, _) = Shell::for_test(session, Lang::En);
        shell.size = WINDOW;
        shell.anim.set_instant(true);
        shell
    }

    fn key(key: KeyCode, ctrl: bool, alt: bool) -> WindowEvent {
        WindowEvent::KeyInput {
            key,
            pressed: true,
            modifiers: aurea::Modifiers { ctrl, alt, ..Default::default() },
        }
    }

    fn pointer(button: MouseButton, pressed: bool, at: (f32, f32)) -> WindowEvent {
        WindowEvent::MouseButton {
            button,
            pressed,
            x: at.0 as _,
            y: at.1 as _,
            modifiers: Default::default(),
            click_count: 1,
            pointer: aurea::window::PointerKind::Mouse,
            time: std::time::Duration::ZERO,
        }
    }

    /// Lays the window out as a frame would, so pointer hits match the drawn controls.
    fn lay_out(shell: &mut Shell) {
        let snapshot = shell.controller.snapshot();
        let sb = shell.sidebar_w();
        shell.hits = view::Hits::new(WINDOW, &snapshot, &[], 1.0, shell.tab_scroll, sb, None, dock::Shown::default());
    }

    #[test]
    fn profile_menu_lists_and_switches_workspaces() {
        let mut shell = shell(1);
        shell.command(Command::CreateWorkspace { name: "Second".to_string() });
        let snapshot = shell.controller.snapshot();
        assert_eq!(snapshot.workspaces.len(), 2);
        let first = snapshot.workspaces[0].id;
        let current = snapshot.workspace;
        assert_ne!(first, current);
        // The button names the current workspace once there are several.
        assert_eq!(shell.workspace_name(&snapshot), "Second");
        lay_out(&mut shell);
        let button = view::profile_area(shell.sidebar_w(), 820.0);
        shell.event(&pointer(MouseButton::Left, true, (button.x + button.w / 2.0, button.y + button.h / 2.0)));
        let menu = shell.menu.as_ref().expect("the workspace menu opens");
        assert_eq!(menu.labels()[..2], ["Workspace 1".to_string(), "\u{2713} Second".to_string()]);
        let (x, y) = menu.item_center(shell.size, 0);
        shell.event(&pointer(MouseButton::Left, true, (x, y)));
        assert_eq!(shell.controller.snapshot().workspace, first);
    }

    #[test]
    fn escape_stops_a_load_that_is_running() {
        let session = Session {
            workspaces: vec![WorkspaceRecord { name: String::new(), profile: Some(DEFAULT_PROFILE), tabs: vec![TabRecord { url: "https://slow.example/".into(), title: "Slow".into(), pinned: false }], selected: Some(0) }],
            current: 0,
        };
        let (mut shell, log) = Shell::for_test(session, Lang::En);
        shell.size = WINDOW;
        let tab = shell.controller.snapshot().tabs[0].id;
        shell.controller.dispatch(Command::Reload(tab));
        log.take();
        shell.event(&key(KeyCode::Escape, false, false));
        assert!(log.take().iter().any(|c| matches!(c, crate::engine::EngineCommand::Stop { tab: t, .. } if *t == tab)), "Escape asks the engine to stop");
    }

    #[test]
    fn find_steps_through_the_matches_and_wraps_and_escape_closes_it() {
        let session = Session {
            workspaces: vec![WorkspaceRecord { name: String::new(), profile: Some(DEFAULT_PROFILE), tabs: vec![TabRecord { url: "https://find.example/".into(), title: "Find".into(), pinned: false }], selected: Some(0) }],
            current: 0,
        };
        let (mut shell, log) = Shell::for_test(session, Lang::En);
        shell.size = WINDOW;
        let matches = [900.0, 1500.0, 2100.0].map(|y| find::Match { x: 10.0, y, width: 40.0, height: 18.0 }).to_vec();
        shell.find = Some(find::Find { input: TextInput::at_end("rust"), current: 0, matches });
        let shift_enter = WindowEvent::KeyInput { key: KeyCode::Enter, pressed: true, modifiers: aurea::Modifiers { shift: true, ..Default::default() } };
        log.take();
        shell.event(&key(KeyCode::Enter, false, false));
        assert_eq!(shell.find.as_ref().map(|f| f.current), Some(1), "Enter moves to the next match");
        assert!(log.take().iter().any(|c| matches!(c, crate::engine::EngineCommand::PageScroll { .. })), "the match is scrolled to");
        shell.event(&shift_enter);
        assert_eq!(shell.find.as_ref().map(|f| f.current), Some(0), "Shift+Enter moves back");
        shell.event(&shift_enter);
        assert_eq!(shell.find.as_ref().map(|f| f.current), Some(2), "back from the first match wraps to the last");
        shell.event(&key(KeyCode::Enter, false, false));
        assert_eq!(shell.find.as_ref().map(|f| f.current), Some(0), "forward from the last wraps to the first");
        shell.event(&key(KeyCode::Escape, false, false));
        assert!(shell.find.is_none(), "Escape closes the find bar");
    }

    fn move_to(at: (f32, f32)) -> WindowEvent {
        WindowEvent::MouseMove { x: at.0 as _, y: at.1 as _, buttons: Default::default(), modifiers: Default::default(), pointer: aurea::window::PointerKind::Mouse, time: std::time::Duration::ZERO }
    }

    #[test]
    fn a_top_band_press_becomes_a_window_move_only_after_the_drag_threshold() {
        let mut shell = shell(2);
        lay_out(&mut shell);
        let empty = (0..1200).map(|x| x as f32).find(|&x| shell.hits.at((x, 8.0)).is_none()).expect("an empty spot on the top band");
        shell.event(&pointer(MouseButton::Left, true, (empty, 8.0)));
        assert!(shell.window_press.is_some(), "the press waits");
        shell.event(&move_to((empty + 2.0, 8.0)));
        assert!(shell.window_press.is_some(), "two pixels is still a click");
        shell.event(&move_to((empty + 5.0, 8.0)));
        assert!(shell.window_press.is_none(), "past the threshold the window move starts");
    }

    #[test]
    fn a_sidebar_edge_press_resizes_only_after_the_drag_threshold() {
        let mut shell = shell(2);
        lay_out(&mut shell);
        let edge = shell.sidebar_w();
        shell.event(&pointer(MouseButton::Left, true, (edge, 300.0)));
        assert!(shell.edge_press.is_some() && !shell.resizing, "the press waits");
        shell.event(&move_to((edge + 2.0, 300.0)));
        assert!(!shell.resizing, "two pixels is still a click");
        shell.event(&move_to((edge + 5.0, 300.0)));
        assert!(shell.resizing && shell.edge_press.is_none(), "past the threshold the edge resizes");
        shell.event(&pointer(MouseButton::Left, false, (edge + 5.0, 300.0)));
        assert!(!shell.resizing, "the release ends the resize");
    }

    #[test]
    fn a_release_on_the_sidebar_edge_ends_a_press_that_never_resized() {
        let mut shell = shell(2);
        lay_out(&mut shell);
        let edge = shell.sidebar_w();
        shell.event(&pointer(MouseButton::Left, true, (edge, 300.0)));
        shell.event(&pointer(MouseButton::Left, false, (edge, 300.0)));
        shell.event(&move_to((edge + 9.0, 300.0)));
        assert!(!shell.resizing && shell.edge_press.is_none(), "a plain click never resizes");
    }

    #[test]
    fn a_release_ends_a_window_press_before_it_moves() {
        let mut shell = shell(2);
        lay_out(&mut shell);
        shell.event(&pointer(MouseButton::Left, true, (600.0, 8.0)));
        shell.event(&pointer(MouseButton::Left, false, (600.0, 8.0)));
        shell.event(&move_to((640.0, 8.0)));
        assert!(shell.window_press.is_none(), "a plain click never becomes a move");
    }

    #[test]
    fn a_tab_needs_the_same_threshold_to_become_a_drag() {
        let mut shell = shell(3);
        lay_out(&mut shell);
        let snapshot = shell.controller.snapshot();
        let tab = snapshot.tabs[1].id;
        let area = view::focus_area(Hit::Tab(tab), &snapshot, WINDOW, dock::Shown::default(), shell.sidebar_w(), 0.0, &[], 0).expect("the tab is on screen");
        let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        shell.event(&pointer(MouseButton::Left, true, (x, y)));
        shell.event(&move_to((x + 3.0, y)));
        assert!(!shell.tab_press.is_some_and(|p| p.active), "three pixels is still a click");
        shell.event(&move_to((x + 5.0, y)));
        assert!(shell.tab_press.is_some_and(|p| p.active), "past four pixels the tab drags");
    }

    #[test]
    fn a_hover_change_asks_only_for_the_controls_it_touches() {
        let mut shell = shell(3);
        lay_out(&mut shell);
        let snapshot = shell.controller.snapshot();
        let tab = snapshot.tabs[1].id;
        let area = view::focus_area(Hit::Tab(tab), &snapshot, WINDOW, dock::Shown::default(), shell.sidebar_w(), 0.0, &[], 0).expect("the tab is on screen");
        let (x, y) = (area.x + area.w / 2.0, area.y + area.h / 2.0);
        shell.event(&WindowEvent::MouseMove { x: x as _, y: y as _, buttons: Default::default(), modifiers: Default::default(), pointer: aurea::window::PointerKind::Mouse, time: std::time::Duration::ZERO });
        let damage = shell.take_damage().expect("a hover change repaints its controls only");
        assert!(damage.x <= area.x && damage.right() >= area.right());
        assert!(damage.w < WINDOW.0 / 2.0 && damage.h < WINDOW.1 / 2.0);
    }

    #[test]
    fn enter_while_composing_hangul_only_ends_the_composition() {
        let mut shell = shell(1);
        shell.event(&key(KeyCode::L, true, false));
        assert!(shell.editing);
        shell.event(&WindowEvent::ImePreedit { text: "한".into(), cursor: None });
        // Enter while a syllable is still being composed commits it, and does not go.
        shell.event(&key(KeyCode::Enter, false, false));
        assert!(shell.editing, "the address stays open while composing");
        shell.event(&WindowEvent::ImePreedit { text: String::new(), cursor: None });
        shell.event(&WindowEvent::TextInput { text: "한".into() });
        assert_eq!(shell.omnibox.text, "한");
        // Enter with nothing composing goes to the typed text (a search here), and leaves the field.
        shell.event(&key(KeyCode::Enter, false, false));
        assert!(!shell.editing);
    }

    #[test]
    fn ctrl_and_shift_clicks_on_links_open_tabs_and_plain_clicks_do_not() {
        assert!(modified_click_command(false, false, "https://a/".into()).is_none());
        assert!(matches!(
            modified_click_command(true, false, "https://a/".into()),
            Some(Command::OpenBackgroundTab { url }) if url == "https://a/"
        ));
        assert!(matches!(
            modified_click_command(false, true, "https://a/".into()),
            Some(Command::OpenTab { input: Some(url) }) if url == "https://a/"
        ));
    }

    #[test]
    fn f11_asks_the_window_to_toggle_fullscreen_from_what_it_reported() {
        let mut shell = shell(1);
        shell.event(&key(KeyCode::F11, false, false));
        assert_eq!(shell.requests.len(), 1);
        assert!(matches!(shell.requests[0], Request::Fullscreen(true)));
        shell.requests.clear();
        shell.event(&WindowEvent::FullscreenChanged(true));
        shell.event(&key(KeyCode::F11, false, false));
        assert!(matches!(shell.requests[0], Request::Fullscreen(false)));
    }

    #[test]
    fn one_line_new_tab_button_stays_on_screen_with_many_tabs() {
        let mut shell = shell(30);
        shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::OneLine);
        lay_out(&mut shell);
        let before = shell.controller.snapshot().tabs.len();
        let button = line::new_tab_area(WINDOW);
        assert!(button.right() <= WINDOW.0 && button.x > 0.0);
        let (x, y) = (button.x + button.w / 2.0, button.y + button.h / 2.0);
        shell.event(&pointer(MouseButton::Left, true, (x, y)));
        shell.event(&pointer(MouseButton::Left, false, (x, y)));
        assert_eq!(shell.controller.snapshot().tabs.len(), before + 1);
    }

    #[test]
    fn digits_select_tabs_and_nine_is_the_last() {
        let mut shell = shell(5);
        let ids: Vec<_> = shell.controller.snapshot().tabs.iter().map(|t| t.id).collect();
        shell.event(&key(KeyCode::Key3, true, false));
        assert_eq!(shell.controller.snapshot().selected, Some(ids[2]));
        shell.event(&key(KeyCode::Key9, true, false));
        assert_eq!(shell.controller.snapshot().selected, Some(ids[4]));
    }

    #[test]
    fn alt_enter_opens_the_typed_address_in_a_new_tab() {
        let mut shell = shell(2);
        shell.focus_omnibox();
        shell.omnibox = TextInput::start("example.org");
        shell.event(&key(KeyCode::Enter, false, true));
        assert!(!shell.editing);
        assert_eq!(shell.controller.snapshot().tabs.len(), 3);
    }

    #[test]
    fn a_chrome_button_fires_on_release_and_not_when_the_pointer_left() {
        let mut shell = shell(1);
        lay_out(&mut shell);
        let back = shell.hits.at((0.0, 0.0));
        assert_eq!(back, None);
        let at = view::layout(WINDOW, dock::Shown::default(), shell.sidebar_w()).back;
        let on = (at.x + at.w / 2.0, at.y + at.h / 2.0);
        lay_out(&mut shell);
        // Press on Back, then release away from it: nothing happens.
        shell.event(&pointer(MouseButton::Left, true, on));
        assert_eq!(shell.button_press, Some(Hit::Back));
        shell.event(&pointer(MouseButton::Left, false, (700.0, 400.0)));
        assert_eq!(shell.button_press, None);
        // Press and release on it: the press is taken again and the click runs.
        shell.event(&pointer(MouseButton::Left, true, on));
        shell.event(&pointer(MouseButton::Left, false, on));
        assert_eq!(shell.button_press, None);
    }

    #[test]
    fn middle_click_closes_a_tab() {
        let mut shell = shell(3);
        lay_out(&mut shell);
        let row = view::row(1, 0.0, shell.sidebar_w());
        let at = (row.x + row.w / 2.0, row.y + row.h / 2.0);
        shell.event(&pointer(MouseButton::Middle, true, at));
        assert_eq!(shell.controller.snapshot().tabs.len(), 2);
    }

    #[test]
    fn ctrl_comma_opens_settings_and_escape_closes_them() {
        let mut shell = shell(1);
        shell.event(&key(KeyCode::Comma, true, false));
        assert!(shell.settings_open);
        shell.event(&key(KeyCode::Escape, false, false));
        assert!(!shell.settings_open);
    }

    /// A dock window with one tab per URL, laid out with its sites.
    fn dock_shell(urls: &[&str]) -> Shell {
        let tabs = urls.iter().map(|u| TabRecord { url: (*u).into(), title: (*u).into(), pinned: false }).collect();
        let session = Session {
            workspaces: vec![WorkspaceRecord { name: String::new(), profile: Some(DEFAULT_PROFILE), tabs, selected: Some(0) }],
            current: 0,
        };
        let (mut shell, _) = Shell::for_test(session, Lang::En);
        shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::Dock);
        shell.size = WINDOW;
        shell.anim.set_instant(true);
        let snapshot = shell.controller.snapshot();
        shell.sync_dock(&snapshot);
        lay_out(&mut shell);
        shell
    }

    /// The centre of site `index`'s cell in the dock.
    fn site_point(index: usize) -> (f32, f32) {
        let (_, controls) = dock::controls(WINDOW).expect("the dock is laid out");
        let a = controls.iter().find(|(c, _)| *c == dock::Control::Site(index)).map(|(_, a)| *a).expect("the site is on screen");
        (a.x + a.w / 2.0, a.y + a.h / 2.0)
    }

    fn tab_order(shell: &Shell) -> Vec<TabId> {
        shell.controller.snapshot().tabs.iter().map(|t| t.id).collect()
    }

    const SITE_URLS: [&str; 4] = ["https://a.example/1", "https://a.example/2", "https://b.example/", "https://c.example/"];

    #[test]
    fn a_site_click_selects_its_first_page() {
        let mut shell = dock_shell(&SITE_URLS);
        let before = tab_order(&shell);
        let at = site_point(1);
        shell.event(&pointer(MouseButton::Left, true, at));
        shell.event(&pointer(MouseButton::Left, false, at));
        let snapshot = shell.controller.snapshot();
        assert_eq!(snapshot.selected, Some(before[2]), "the site b page is selected");
        assert_eq!(tab_order(&shell), before, "a click reorders nothing");
        assert!(shell.site_press.is_none());
    }

    #[test]
    fn dragging_a_site_onto_another_moves_its_first_page_there() {
        let mut shell = dock_shell(&SITE_URLS);
        let before = tab_order(&shell);
        let from = site_point(0);
        shell.event(&pointer(MouseButton::Left, true, from));
        shell.event(&move_to(site_point(2)));
        assert!(shell.site_press.is_some_and(|p| p.active), "past the threshold the site drags");
        shell.event(&pointer(MouseButton::Left, false, site_point(2)));
        assert!(shell.site_press.is_none(), "the release ends the drag");
        let after = tab_order(&shell);
        assert_eq!(after.len(), before.len());
        assert_ne!(after, before, "the drag reorders the tabs");
        let pos = |id: TabId| after.iter().position(|t| *t == id).expect("the tab is still open");
        assert!(pos(before[0]) > pos(before[2]), "site a's first page lands after site b's page");
    }

    #[test]
    fn a_drag_released_on_its_own_site_or_on_nothing_moves_no_tab() {
        let mut shell = dock_shell(&SITE_URLS);
        let before = tab_order(&shell);
        let from = site_point(0);
        shell.event(&pointer(MouseButton::Left, true, from));
        shell.event(&move_to((from.0 + 40.0, from.1)));
        shell.event(&pointer(MouseButton::Left, false, from));
        assert_eq!(tab_order(&shell), before, "dropped on its own site");
        let empty = (0..WINDOW.0 as i32).map(|x| (x as f32, WINDOW.1 / 2.0)).find(|&p| shell.hits.at(p).is_none()).expect("an empty spot");
        shell.event(&pointer(MouseButton::Left, true, site_point(1)));
        shell.event(&move_to(empty));
        shell.event(&pointer(MouseButton::Left, false, empty));
        assert_eq!(tab_order(&shell), before, "dropped on nothing");
        assert!(shell.site_press.is_none());
    }

    #[test]
    fn tab_key_walks_the_dock_controls_in_layout_order_and_wraps() {
        let mut shell = dock_shell(&SITE_URLS);
        let (_, controls) = dock::controls(WINDOW).expect("the dock is laid out");
        let expected: Vec<Hit> = controls.iter().filter_map(|(c, _)| view::dock_hit(*c)).collect();
        assert_eq!(shell.focus_order(), expected);
        let unique: std::collections::HashSet<_> = expected.iter().collect();
        assert_eq!(unique.len(), expected.len(), "no control is reached twice");
        for want in &expected {
            shell.event(&key(KeyCode::Tab, false, false));
            assert_eq!(shell.focus, Some(*want));
        }
        shell.event(&key(KeyCode::Tab, false, false));
        assert_eq!(shell.focus, Some(expected[0]), "Tab wraps to the first control");
        shell.event(&WindowEvent::KeyInput { key: KeyCode::Tab, pressed: true, modifiers: aurea::Modifiers { shift: true, ..Default::default() } });
        assert_eq!(shell.focus, Some(*expected.last().expect("controls")), "Shift+Tab goes back, wrapping to the last");
    }
}

#[cfg(test)]
mod address_key_tests {
    use super::*;
    use crate::browser::session::{Session, TabRecord, WorkspaceRecord};
    use crate::browser::DEFAULT_PROFILE;

    #[test]
    fn ctrl_k_alt_d_and_f6_all_open_the_address() {
        let tabs = vec![TabRecord { url: "https://t.example/".into(), title: "T".into(), pinned: false }];
        let session = Session {
            workspaces: vec![WorkspaceRecord { name: String::new(), profile: Some(DEFAULT_PROFILE), tabs, selected: Some(0) }],
            current: 0,
        };
        for (key, ctrl, alt) in [(KeyCode::K, true, false), (KeyCode::D, false, true), (KeyCode::F6, false, false)] {
            let (mut shell, _) = Shell::for_test(session.clone(), Lang::En);
            shell.event(&WindowEvent::KeyInput {
                key,
                pressed: true,
                modifiers: aurea::Modifiers { ctrl, alt, ..Default::default() },
            });
            assert!(shell.editing, "{key:?} should open the address");
        }
    }
}

#[cfg(test)]
mod input_path_tests {
    use super::*;
    use crate::browser::session::{Session, TabRecord, WorkspaceRecord};
    use crate::browser::DEFAULT_PROFILE;
    use crate::engine::EngineCommand;
    use crate::storage::settings::{BarStyle, Edge, TabLayout};

    const WINDOW: (f32, f32) = (1280.0, 820.0);

    /// A window of `urls` tabs in the dock, the bar floating at the bottom over the page.
    fn floating(urls: &[&str]) -> (Shell, crate::engine::fake::FakeLog) {
        let tabs = urls.iter().map(|u| TabRecord { url: (*u).into(), title: (*u).into(), pinned: false }).collect();
        let session = Session {
            workspaces: vec![WorkspaceRecord { name: String::new(), profile: Some(DEFAULT_PROFILE), tabs, selected: Some(0) }],
            current: 0,
        };
        let (mut shell, log) = Shell::for_test(session, Lang::En);
        shell.registry.borrow_mut().change_settings(|s| {
            s.tabs = TabLayout::Dock;
            s.sites_edge = Edge::Bottom;
            s.bar_edge = Edge::Bottom;
            s.bar_style = BarStyle::Floating;
        });
        shell.size = WINDOW;
        shell.anim.set_instant(true);
        let snapshot = shell.controller.snapshot();
        shell.sync_dock(&snapshot);
        shell.hits = view::Hits::new(WINDOW, &snapshot, &[], 1.0, 0.0, 0.0, None, dock::Shown::default());
        (shell, log)
    }

    fn relay(shell: &mut Shell) {
        let snapshot = shell.controller.snapshot();
        shell.sync_dock(&snapshot);
        shell.hits = view::Hits::new(WINDOW, &snapshot, &[], 1.0, 0.0, 0.0, shell.open_site.as_deref(), dock::Shown::default());
    }

    /// Empty bar space: a point on the bar where no control is.
    fn bar_background(shell: &Shell) -> (f32, f32) {
        let (frame, _) = dock::controls(WINDOW).expect("the dock is laid out");
        let y = frame.bar.y + frame.bar.h / 2.0;
        (0..frame.bar.w as i32)
            .map(|i| (frame.bar.x + i as f32, y))
            .find(|&p| shell.hits.at(p).is_none())
            .expect("some empty bar space")
    }

    fn centre_of(shell: &Shell, hit: Hit) -> (f32, f32) {
        let (_, controls) = dock::controls(WINDOW).expect("the dock is laid out");
        let area = controls.iter().find(|(c, _)| view::dock_hit(*c) == Some(hit)).map(|(_, a)| *a).expect("the control is shown");
        let _ = shell;
        (area.x + area.w / 2.0, area.y + area.h / 2.0)
    }

    const PAGE: (f32, f32) = (640.0, 300.0);

    fn move_to(shell: &mut Shell, at: (f32, f32)) {
        shell.event(&WindowEvent::MouseMove { x: at.0 as _, y: at.1 as _, buttons: Default::default(), modifiers: Default::default(), pointer: aurea::window::PointerKind::Mouse, time: std::time::Duration::ZERO });
    }

    fn press(shell: &mut Shell, at: (f32, f32), pressed: bool) {
        shell.event(&WindowEvent::MouseButton {
            button: MouseButton::Left,
            pressed,
            x: at.0 as _,
            y: at.1 as _,
            modifiers: Default::default(),
            click_count: 1,
            pointer: aurea::window::PointerKind::Mouse,
            time: std::time::Duration::ZERO,
        });
    }

    fn page_commands(log: &crate::engine::fake::FakeLog) -> Vec<EngineCommand> {
        log.take().into_iter().filter(|c| matches!(c, EngineCommand::PagePointerDown { .. } | EngineCommand::PagePointerUp { .. } | EngineCommand::PagePointerMove { .. } | EngineCommand::PageWheel { .. } | EngineCommand::PageKey { .. })).collect()
    }

    #[test]
    fn a_press_on_the_page_released_on_the_bar_clicks_nothing() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        move_to(&mut shell, PAGE);
        press(&mut shell, PAGE, true);
        let bar = bar_background(&shell);
        move_to(&mut shell, bar);
        press(&mut shell, bar, false);
        let up = page_commands(&log).into_iter().find_map(|c| match c {
            EngineCommand::PagePointerUp { x, y, .. } => Some((x, y)),
            _ => None,
        });
        let (x, y) = up.expect("the page hears the release");
        assert!(x < 0.0 && y < 0.0, "a release off the page clicks nothing, got {x},{y}");
    }

    #[test]
    fn a_press_on_a_control_released_elsewhere_does_nothing() {
        let (mut shell, _log) = floating(&["https://a.example/"]);
        let menu = centre_of(&shell, Hit::Menu);
        move_to(&mut shell, menu);
        press(&mut shell, menu, true);
        move_to(&mut shell, PAGE);
        press(&mut shell, PAGE, false);
        assert!(shell.menu.is_none(), "a control press released elsewhere is cancelled");
        // The same press released on the control opens it.
        move_to(&mut shell, menu);
        press(&mut shell, menu, true);
        press(&mut shell, menu, false);
        assert!(shell.menu.is_some(), "released on the control, it opens");
    }

    #[test]
    fn the_hover_leaves_the_page_when_the_pointer_moves_onto_the_bar() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        move_to(&mut shell, PAGE);
        let _ = log.take();
        let bar = bar_background(&shell);
        move_to(&mut shell, bar);
        let last = page_commands(&log).into_iter().rev().find_map(|c| match c {
            EngineCommand::PagePointerMove { x, y, .. } => Some((x, y)),
            _ => None,
        });
        let (x, y) = last.expect("the page hears the pointer leave");
        assert!(x < 0.0 && y < 0.0, "the page sees no pointer over the bar");
        assert_eq!(shell.cursor, aurea::CursorIcon::Default, "the arrow shows over the bar");
    }

    #[test]
    fn leaving_the_window_ends_the_hover() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        move_to(&mut shell, PAGE);
        let _ = log.take();
        shell.event(&WindowEvent::MouseExited);
        let last = page_commands(&log).into_iter().rev().find_map(|c| match c {
            EngineCommand::PagePointerMove { x, y, .. } => Some((x, y)),
            _ => None,
        });
        let (x, y) = last.expect("the page hears the pointer leave the window");
        assert!(x < 0.0 && y < 0.0);
        assert_eq!(shell.mouse, (-1.0, -1.0));
    }

    #[test]
    fn the_wheel_over_the_bar_does_not_scroll_the_page() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        let bar = bar_background(&shell);
        move_to(&mut shell, bar);
        let _ = log.take();
        shell.event(&WindowEvent::Scroll(aurea::window::ScrollEvent::wheel(0.0, -1.0, 40.0, Default::default())));
        assert!(!page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PageWheel { .. })), "the page does not scroll");
        move_to(&mut shell, PAGE);
        let _ = log.take();
        shell.event(&WindowEvent::Scroll(aurea::window::ScrollEvent::wheel(0.0, -1.0, 40.0, Default::default())));
        assert!(page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PageWheel { .. })), "over the page it scrolls");
    }

    #[test]
    fn a_click_on_the_bar_background_focuses_the_address_and_not_the_page() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        let bar = bar_background(&shell);
        move_to(&mut shell, bar);
        press(&mut shell, bar, true);
        press(&mut shell, bar, false);
        assert!(shell.editing, "the address takes the click");
        assert!(!page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PagePointerDown { .. })));
    }

    #[test]
    fn an_outside_press_closes_the_menu_and_does_not_click_the_page() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        assert!(shell.open_main_menu());
        relay(&mut shell);
        move_to(&mut shell, PAGE);
        let _ = log.take();
        press(&mut shell, PAGE, true);
        press(&mut shell, PAGE, false);
        assert!(shell.menu.is_none(), "the menu closes");
        assert!(!page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PagePointerDown { .. })), "the page is not clicked");
    }

    #[test]
    fn an_outside_press_closes_the_site_panel_and_does_not_click_the_page() {
        let (mut shell, log) = floating(&["https://a.example/1", "https://a.example/2", "https://b.example/"]);
        shell.open_site = Some("a.example".to_string());
        relay(&mut shell);
        move_to(&mut shell, PAGE);
        let _ = log.take();
        press(&mut shell, PAGE, true);
        press(&mut shell, PAGE, false);
        assert!(shell.open_site.is_none(), "the panel closes");
        assert!(!page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PagePointerDown { .. })), "the page is not clicked");
    }

    #[test]
    fn keys_go_to_the_address_while_it_is_edited_and_to_the_page_otherwise() {
        let (mut shell, log) = floating(&["https://a.example/"]);
        shell.focus_omnibox();
        let _ = log.take();
        shell.event(&WindowEvent::KeyInput { key: KeyCode::A, pressed: true, modifiers: Default::default() });
        assert!(!page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PageKey { .. })), "typing in the address reaches no page");
        shell.editing = false;
        shell.page_focus = true;
        let _ = log.take();
        shell.event(&WindowEvent::KeyInput { key: KeyCode::A, pressed: true, modifiers: Default::default() });
        assert!(page_commands(&log).iter().any(|c| matches!(c, EngineCommand::PageKey { .. })), "with the page focused, the page gets the key");
    }

    #[test]
    fn a_drag_on_empty_bar_space_moves_the_window_and_a_drag_on_a_control_does_not() {
        let (mut shell, _log) = floating(&["https://a.example/"]);
        let bar = bar_background(&shell);
        move_to(&mut shell, bar);
        press(&mut shell, bar, true);
        assert!(shell.window_press.is_some(), "a press on empty bar space waits for a drag");
        press(&mut shell, bar, false);
        let menu = centre_of(&shell, Hit::Menu);
        move_to(&mut shell, menu);
        press(&mut shell, menu, true);
        assert!(shell.window_press.is_none(), "a press on a control never starts a window move");
        assert!(shell.button_press.is_some(), "the control takes the press");
    }

    #[test]
    fn the_page_is_not_a_drag_region_when_the_bar_is_at_the_bottom() {
        let (mut shell, _log) = floating(&["https://a.example/"]);
        // The top of the page is content, not window chrome: a press there starts no window move.
        move_to(&mut shell, (640.0, 10.0));
        press(&mut shell, (640.0, 10.0), true);
        assert!(shell.window_press.is_none());
    }

    #[test]
    fn a_click_on_the_page_takes_focus_from_the_address() {
        let (mut shell, _log) = floating(&["https://a.example/"]);
        shell.focus_omnibox();
        assert!(shell.editing);
        move_to(&mut shell, PAGE);
        press(&mut shell, PAGE, true);
        press(&mut shell, PAGE, false);
        assert!(!shell.editing, "the page takes the click and the address lets go");
        assert!(shell.page_focus, "the keyboard goes to the page");
    }

    #[test]
    fn escape_restores_the_address_it_was_editing() {
        let (mut shell, _log) = floating(&["https://a.example/"]);
        shell.focus_omnibox();
        let escape = WindowEvent::KeyInput { key: KeyCode::Escape, pressed: true, modifiers: Default::default() };
        shell.event(&WindowEvent::KeyInput { key: KeyCode::Z, pressed: true, modifiers: Default::default() });
        // The first Escape closes the suggestions the typing opened; the second restores the address.
        shell.event(&escape);
        assert!(shell.editing, "the first Escape only closes the suggestions");
        shell.event(&escape);
        assert!(!shell.editing, "the second Escape leaves the address");
        assert_eq!(shell.omnibox.text, "", "the typed text is gone");
    }
}
