//! The browser window. Everything is drawn on one Aurea canvas from
//! controller snapshots; input becomes controller commands.

mod draw;
mod lang;
mod menu;
#[cfg(feature = "celeris")]
mod page;
mod view;

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use aurea::elements::{Orientation, Stack};
use aurea::render::{Canvas, DrawingContext, RendererBackend, request_canvas_redraw};
use aurea::{AureaResult, Container, KeyCode, MouseButton, Window, WindowEvent};

use crate::app::{AppController, Command, Viewport};
use crate::browser::shortcuts::{self, Key, Mods, Shortcut};
use crate::browser::{TabId, WorkspaceId};
use crate::engine::{Engine, EngineEvent, EventQueue, event_queue};
use crate::storage::SessionWriter;
use draw::Area;
use lang::{Lang, Text};
use view::Hit;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 820;
const EVENT_QUEUE: usize = 256;
const WHEEL_STEP: f32 = 48.0;

/// Window state: the controller plus what only the UI cares about.
pub struct Shell {
    controller: AppController,
    events: EventQueue,
    #[cfg(feature = "celeris")]
    surfaces: Option<crate::engine::celeris::Surfaces>,
    lang: Lang,
    omnibox: String,
    editing: bool,
    /// The first key typed replaces the whole omnibox text.
    replace_on_type: bool,
    /// Text the input method is composing in the omnibox, not yet typed.
    preedit: String,
    /// Where the omnibox caret was last drawn, for the input method.
    ime_area: Option<aurea::render::Rect>,
    /// An open context menu.
    menu: Option<menu::Menu>,
    mouse: (f32, f32),
    size: (f32, f32),
    page: Area,
    scroll: HashMap<TabId, f32>,
    viewport_sent: Option<Viewport>,
    writer: Option<SessionWriter>,
    saved_revision: Option<u64>,
}

impl Shell {
    fn drain_events(&mut self) -> bool {
        let mut changed = false;
        while let Some(event) = self.events.try_recv() {
            changed |= match event {
                EngineEvent::Shortcut { shortcut, .. } => self.perform(shortcut),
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

    /// Saves what is left and waits for the write. On window close.
    fn shut_down(&mut self) {
        self.persist();
        if let Some(writer) = &mut self.writer {
            writer.finish();
        }
    }

    fn command(&mut self, command: Command) -> bool {
        self.controller.dispatch(command)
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

    fn content_height(&self, _tab: TabId) -> f32 {
        #[cfg(feature = "celeris")]
        if let Some(frame) = self.surfaces.as_ref().and_then(|s| s.frame(_tab)) {
            return page::content_height(&frame);
        }
        0.0
    }

    /// Paints the engine's latest frame for `tab`. False if there is none.
    fn paint_frame(
        &self,
        _ctx: &mut dyn DrawingContext,
        _area: Area,
        _tab: TabId,
        _family: &str,
    ) -> AureaResult<bool> {
        #[cfg(feature = "celeris")]
        if let Some(frame) = self.surfaces.as_ref().and_then(|s| s.frame(_tab)) {
            let scroll = self.scroll.get(&_tab).copied().unwrap_or(0.0);
            page::paint(_ctx, _area, &frame, scroll, _family)?;
            return Ok(true);
        }
        Ok(false)
    }

    fn scroll_by(&mut self, dy: f32) -> bool {
        let Some(tab) = self.selected() else {
            return false;
        };
        let max = (self.content_height(tab) - self.page.h).max(0.0);
        let scroll = self.scroll.entry(tab).or_insert(0.0);
        let before = *scroll;
        *scroll = (*scroll + dy).clamp(0.0, max);
        before != *scroll
    }

    fn focus_omnibox(&mut self) {
        let snapshot = self.controller.snapshot();
        self.omnibox = snapshot
            .selected_tab()
            .filter(|t| !crate::browser::navigation::is_internal(&t.url))
            .map(|t| t.url.clone())
            .unwrap_or_default();
        self.editing = true;
        self.replace_on_type = true;
        self.preedit.clear();
        self.command(Command::ReleaseFocus);
    }

    fn submit_omnibox(&mut self) -> bool {
        self.editing = false;
        self.preedit.clear();
        let input = std::mem::take(&mut self.omnibox);
        match self.selected() {
            Some(tab) => {
                self.scroll.remove(&tab);
                self.command(Command::Navigate { tab, input })
            }
            None => self.command(Command::OpenTab { input: Some(input) }),
        }
    }

    /// Handles one window event. Returns whether to redraw.
    fn event(&mut self, event: &WindowEvent) -> bool {
        if self.menu.is_some()
            && let Some(redraw) = self.menu_event(event)
        {
            return redraw;
        }
        if self.editing
            && let Some(redraw) = self.omnibox_event(event)
        {
            return redraw;
        }
        match event {
            WindowEvent::MouseMove { x, y, .. } => {
                let snapshot = self.controller.snapshot();
                let before = view::hit_test(self.size, &snapshot, self.mouse);
                self.mouse = (*x as f32, *y as f32);
                before != view::hit_test(self.size, &snapshot, self.mouse)
            }
            WindowEvent::MouseButton {
                button,
                pressed: true,
                x,
                y,
                ..
            } => {
                self.mouse = (*x as f32, *y as f32);
                self.click(*button)
            }
            WindowEvent::MouseWheel { delta_y, .. } => {
                self.page.contains(self.mouse) && self.scroll_by(-(*delta_y as f32) * WHEEL_STEP)
            }
            WindowEvent::KeyInput {
                key,
                pressed: true,
                modifiers,
            } => self.shortcut(
                *key,
                modifiers.ctrl || modifiers.meta,
                modifiers.shift,
                modifiers.alt,
            ),
            _ => false,
        }
    }

    /// Input while a context menu is open: a click picks or dismisses,
    /// Escape dismisses. `None` lets the event fall through.
    fn menu_event(&mut self, event: &WindowEvent) -> Option<bool> {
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
                let picked = self.menu.take().and_then(|m| m.pick(self.size, self.mouse));
                if let Some(command) = picked {
                    self.command(command);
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
            Command::SetPinned { tab, pinned },
        ));
        for (i, workspace) in snapshot.workspaces.iter().enumerate() {
            if workspace.id != snapshot.workspace {
                let name = view::workspace_label(self, workspace, i);
                let label = self.lang.text(Text::MoveTo).replace("{}", &name);
                let command = Command::MoveTabToWorkspace {
                    tab,
                    workspace: workspace.id,
                };
                items.push((label, command));
            }
        }
        items.push((
            self.lang.text(Text::CloseTab).to_string(),
            Command::CloseTab(tab),
        ));
        self.menu = menu::Menu::new(self.mouse, items);
        true
    }

    fn open_workspace_menu(&mut self, workspace: WorkspaceId) -> bool {
        if self.controller.snapshot().workspaces.len() < 2 {
            return false;
        }
        let items = vec![
            (
                self.lang.text(Text::CloseWorkspaceKeepTabs).to_string(),
                Command::DeleteWorkspace {
                    workspace,
                    close_tabs: false,
                },
            ),
            (
                self.lang.text(Text::CloseWorkspaceAndTabs).to_string(),
                Command::DeleteWorkspace {
                    workspace,
                    close_tabs: true,
                },
            ),
        ];
        self.menu = menu::Menu::new(self.mouse, items);
        true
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

    fn click(&mut self, button: MouseButton) -> bool {
        let snapshot = self.controller.snapshot();
        let hit = view::hit_test(self.size, &snapshot, self.mouse);
        let was_editing = std::mem::replace(&mut self.editing, false);
        let tab = self.selected();
        match (button, hit) {
            (MouseButton::Left, Some(Hit::Omnibox)) => {
                self.focus_omnibox();
                true
            }
            (MouseButton::Left, Some(Hit::NewTab)) => {
                self.command(Command::OpenTab { input: None });
                self.focus_omnibox();
                true
            }
            (MouseButton::Left, Some(Hit::Tab(id))) => {
                self.command(Command::SelectTab(id)) || was_editing
            }
            (MouseButton::Right, Some(Hit::Tab(id) | Hit::CloseTab(id))) => self.open_tab_menu(id),
            (MouseButton::Left, Some(Hit::Workspace(id))) => {
                self.command(Command::SwitchWorkspace(id)) || was_editing
            }
            (MouseButton::Right, Some(Hit::Workspace(id))) => self.open_workspace_menu(id),
            (MouseButton::Left, Some(Hit::NewWorkspace)) => {
                self.command(Command::CreateWorkspace {
                    name: String::new(),
                });
                self.focus_omnibox();
                true
            }
            (MouseButton::Left, Some(Hit::CloseTab(id)))
            | (MouseButton::Middle, Some(Hit::Tab(id))) => {
                self.scroll.remove(&id);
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
            Shortcut::Back => tab.is_some_and(|t| self.command(Command::Back(t))),
            Shortcut::Forward => tab.is_some_and(|t| self.command(Command::Forward(t))),
            Shortcut::NextWorkspace => self.cycle_workspace(true),
            Shortcut::PreviousWorkspace => self.cycle_workspace(false),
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

    /// Typing in the omnibox. `None` lets the event fall through.
    fn omnibox_event(&mut self, event: &WindowEvent) -> Option<bool> {
        match event {
            WindowEvent::ImePreedit { text, .. } => {
                if !text.is_empty() && std::mem::take(&mut self.replace_on_type) {
                    self.omnibox.clear();
                }
                self.preedit.clone_from(text);
                Some(true)
            }
            WindowEvent::TextInput { text } => {
                if std::mem::take(&mut self.replace_on_type) {
                    self.omnibox.clear();
                }
                self.omnibox.push_str(text);
                Some(true)
            }
            WindowEvent::KeyInput {
                key,
                pressed: true,
                modifiers,
            } => {
                let ctrl = modifiers.ctrl || modifiers.meta;
                match key {
                    KeyCode::Enter => Some(self.submit_omnibox() || true),
                    KeyCode::Escape => {
                        self.editing = false;
                        self.omnibox.clear();
                        self.preedit.clear();
                        Some(true)
                    }
                    KeyCode::Backspace => {
                        if std::mem::take(&mut self.replace_on_type) || ctrl {
                            self.omnibox.clear();
                        } else {
                            self.omnibox.pop();
                        }
                        Some(true)
                    }
                    KeyCode::A if ctrl => {
                        self.replace_on_type = true;
                        Some(true)
                    }
                    KeyCode::C if ctrl => {
                        let _ = aurea::set_clipboard_text(&self.omnibox);
                        Some(false)
                    }
                    KeyCode::V if ctrl => {
                        if let Some(text) = aurea::clipboard_text() {
                            if std::mem::take(&mut self.replace_on_type) {
                                self.omnibox.clear();
                            }
                            self.omnibox.push_str(text.trim());
                        }
                        Some(true)
                    }
                    KeyCode::Left | KeyCode::Right | KeyCode::Home | KeyCode::End => {
                        self.replace_on_type = false;
                        Some(true)
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}

/// The shortcut key for an Aurea key code, if it is one.
fn shortcut_key(key: KeyCode) -> Option<Key> {
    Some(match key {
        KeyCode::T => Key::T,
        KeyCode::W => Key::W,
        KeyCode::L => Key::L,
        KeyCode::R => Key::R,
        KeyCode::Tab => Key::Tab,
        KeyCode::F5 => Key::F5,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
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
        Key::Tab => KeyCode::Tab,
        Key::F5 => KeyCode::F5,
        Key::Left => KeyCode::Left,
        Key::Right => KeyCode::Right,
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

/// Builds the window around `make_engine` and runs until it closes.
/// `start` is opened in the first tab instead of the new-tab page.
pub fn run<F>(make_engine: F, startup: Startup) -> AureaResult<()>
where
    F: FnOnce(EngineHost) -> EngineSetup,
{
    let mut window = Window::new("Rune", WIDTH as i32, HEIGHT as i32)?;
    let canvas = Canvas::new(WIDTH, HEIGHT, RendererBackend::Cpu)?;
    canvas.set_background_color(draw::color::PAGE);
    let id = canvas.id();
    let mut layout = Stack::new(Orientation::Vertical)?;
    layout.add(canvas.clone())?;
    window.set_content(layout)?;
    claim_shortcuts(&window);
    let window = Rc::new(window);

    // Engine threads wake the UI by asking for a redraw; the draw drains
    // the queue first.
    let (sink, events) = event_queue(
        EVENT_QUEUE,
        Some(Arc::new(move || request_canvas_redraw(id))),
    );
    let setup = make_engine(EngineHost {
        sink,
        window: Rc::clone(&window),
        profile: crate::browser::DEFAULT_PROFILE,
    });
    let shell = Rc::new(RefCell::new(Shell {
        controller: AppController::restore(setup.engine, startup.session),
        events,
        #[cfg(feature = "celeris")]
        surfaces: setup.surfaces,
        lang: Lang::detect(),
        omnibox: String::new(),
        editing: true,
        replace_on_type: false,
        preedit: String::new(),
        ime_area: None,
        menu: None,
        mouse: (0.0, 0.0),
        size: (WIDTH as f32, HEIGHT as f32),
        page: Area::default(),
        scroll: HashMap::new(),
        viewport_sent: None,
        writer: startup.writer,
        saved_revision: None,
    }));

    {
        let mut s = shell.borrow_mut();
        if let Some(input) = startup.open {
            s.command(Command::OpenTab { input: Some(input) });
        }
        // Start typing straight away on a new-tab page.
        s.editing = s
            .controller
            .snapshot()
            .selected_tab()
            .is_some_and(|t| t.state == crate::browser::LoadState::Internal);
        s.saved_revision = Some(s.controller.revision());
    }

    // Native child views can deliver window messages while the shell is
    // busy inside an engine call; those re-entrant calls back off instead
    // of borrowing twice.
    let drawn = Rc::clone(&shell);
    let ime_window = Rc::clone(&window);
    let mut ime_sent = None;
    canvas.set_draw_callback(move |ctx| {
        let Ok(mut s) = drawn.try_borrow_mut() else {
            request_canvas_redraw(id);
            return Ok(());
        };
        s.drain_events();
        s.persist();
        let result = view::draw(ctx, &mut s);
        // Keep the input method's candidate window at the omnibox caret.
        if let Some(area) = s.ime_area
            && ime_sent != Some(area)
        {
            ime_sent = Some(area);
            let _ = ime_window.set_ime_cursor_area(area);
        }
        if let Err(e) = &result {
            log::error!(target: "ui", "draw: {}", e);
        }
        result
    })?;

    let input = Rc::clone(&shell);
    window.on_event(move |event| {
        let Ok(mut s) = input.try_borrow_mut() else {
            return;
        };
        if matches!(event, WindowEvent::CloseRequested) {
            s.shut_down();
            return;
        }
        let redraw = s.event(&event) || matches!(event, WindowEvent::Resized { .. });
        s.persist();
        drop(s);
        if redraw {
            request_canvas_redraw(id);
        }
    });

    window.show();
    window.run()
}

/// What the window starts with.
#[derive(Default)]
pub struct Startup {
    /// The saved session to bring back.
    pub session: crate::browser::session::Session,
    /// Opened in a new tab after the session is restored.
    pub open: Option<String>,
    /// Where changes are saved; none means nothing is saved.
    pub writer: Option<SessionWriter>,
}

/// What an engine factory gets to build its engine.
pub struct EngineHost {
    pub sink: crate::engine::EventSink,
    /// The window native child views attach to.
    pub window: Rc<Window>,
    pub profile: crate::browser::ProfileId,
}

/// What an engine factory hands back to the window.
pub struct EngineSetup {
    pub engine: Box<dyn Engine>,
    #[cfg(feature = "celeris")]
    pub surfaces: Option<crate::engine::celeris::Surfaces>,
}
