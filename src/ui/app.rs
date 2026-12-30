//! The application: its windows, one per profile, and private windows.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use aurea::elements::{Axis, Stack};
use aurea::render::{Canvas, ImageSet, request_canvas_redraw};
use aurea::{AureaResult, Container, Window, WindowEvent};

use super::draw::{self, Area};
use super::lang::{Lang, Text};
use super::text_input::TextInput;
use super::{Shell, claim_shortcuts, view};
use crate::app::{AppController, Command};
use crate::browser::session::Session;
use crate::browser::{DEFAULT_PROFILE, LoadState, ProfileId};
use crate::engine::event_queue;
use crate::storage::SessionWriter;
use crate::storage::icons::IconStore;
use crate::storage::history::HistoryStore;
use crate::storage::registry::Registry;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 820;
const EVENT_QUEUE: usize = 256;
const MAX_ICON_BYTES: usize = 1024 * 1024;

/// The app's icon, drawn apart for the smallest sizes.
fn window_icon() -> AureaResult<ImageSet> {
    ImageSet::from_pngs(
        &[
            include_bytes!("../../assets/icon/rune-16.png"),
            include_bytes!("../../assets/icon/rune-20.png"),
            include_bytes!("../../assets/icon/rune-24.png"),
            include_bytes!("../../assets/icon/rune-32.png"),
            include_bytes!("../../assets/icon/rune-40.png"),
            include_bytes!("../../assets/icon/rune-48.png"),
            include_bytes!("../../assets/icon/rune-64.png"),
            include_bytes!("../../assets/icon/rune-256.png"),
        ],
        MAX_ICON_BYTES,
    )
}

/// What kind of browser window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowKind {
    /// The main window: workspaces each browse with their own profile, and
    /// the layout is saved.
    Normal,
    /// Nothing kept: every view is private and nothing is saved.
    Private,
    /// Rune's own engine, Celeris with Liora, for testing it. Nothing saved.
    EngineTest,
}

/// Something a window asks the application to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    NewPrivateWindow,
    NewCelerisWindow,
    /// Makes the window fullscreen, or leaves fullscreen. Needs the window itself.
    Fullscreen(bool),
}

/// What an engine factory gets to build an engine for one window.
pub struct EngineHost {
    pub sink: crate::engine::EventSink,
    /// The window native child views attach to.
    pub window: Rc<Window>,
    pub kind: WindowKind,
}

/// What an engine factory hands back.
pub struct EngineSetup {
    pub engine: Box<dyn crate::engine::Engine>,
    #[cfg(feature = "celeris")]
    pub surfaces: Option<crate::engine::celeris::Surfaces>,
}

pub type EngineFactory = Rc<dyn Fn(EngineHost) -> EngineSetup>;

struct BrowserWindow {
    window: Rc<Window>,
}

pub struct App {
    me: Weak<App>,
    factory: EngineFactory,
    registry: Rc<RefCell<Registry>>,
    lang: Lang,
    windows: RefCell<Vec<BrowserWindow>>,
}

impl App {
    pub fn new(factory: EngineFactory, registry: Registry) -> Rc<Self> {
        let lang = Lang::resolve(registry.settings().language);
        #[cfg(feature = "celeris")]
        crate::engine::celeris::set_page_language(lang.tag());
        Rc::new_cyclic(|me| Self {
            me: me.clone(),
            factory,
            registry: Rc::new(RefCell::new(registry)),
            lang,
            windows: RefCell::new(Vec::new()),
        })
    }

    /// A profile's label: its name, "Default" for the unnamed default, or
    /// "Private" for none.
    pub fn profile_label(lang: Lang, registry: &Registry, id: Option<ProfileId>) -> String {
        let Some(id) = id else {
            return lang.text(Text::Private).to_string();
        };
        registry
            .get(id)
            .map(|p| p.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| lang.text(Text::DefaultProfile).to_string())
    }

    pub fn handle(&self, request: Request) {
        log::debug!(target: "ui", "window request: {request:?}");
        let result = match request {
            Request::NewPrivateWindow => self.open_window(WindowKind::Private, None).map(|_| ()),
            Request::NewCelerisWindow => self.open_window(WindowKind::EngineTest, None).map(|_| ()),
            Request::Fullscreen(_) => Ok(()),
        };
        if let Err(e) = result {
            log::error!(target: "ui", "could not open a window: {e}");
        }
    }

    /// The saved layout and a writer for it; a private window gets neither.
    /// The first time, the layout saved by older builds in the default
    /// profile's folder is brought over. With `RUNE_NO_RESTORE=1` the saved
    /// layout is neither loaded nor overwritten by this run.
    fn storage(kind: WindowKind) -> (Session, Option<SessionWriter>) {
        if kind != WindowKind::Normal || std::env::var("RUNE_NO_RESTORE").is_ok_and(|v| v == "1") {
            return (Session::default(), None);
        }
        let db = crate::paths::session_db();
        if let Some(dir) = db.parent()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            log::error!(target: "storage", "cannot create {}: {e}", dir.display());
            return (Session::default(), None);
        }
        let older = crate::paths::metadata_db(DEFAULT_PROFILE);
        let source = if db.exists() || !older.exists() {
            &db
        } else {
            &older
        };
        let session = crate::storage::load(source);
        let writer = SessionWriter::spawn(db)
            .map_err(|e| log::error!(target: "storage", "session writer: {e}"))
            .ok();
        (session, writer)
    }

    fn title(&self, kind: WindowKind) -> String {
        match kind {
            WindowKind::Normal => "Rune".to_string(),
            WindowKind::Private => format!("Rune — {}", self.lang.text(Text::Private)),
            WindowKind::EngineTest => format!("Rune — {}", self.lang.text(Text::CelerisTest)),
        }
    }

    /// Opens a browser window; `open` goes in a new tab.
    pub fn open_window(&self, kind: WindowKind, open: Option<String>) -> AureaResult<Rc<Window>> {
        let mut window = Window::new(&self.title(kind), (WIDTH as u32, HEIGHT as u32))?;
        if let Err(e) = window_icon().and_then(|icon| window.set_icon_set(&icon)) {
            log::warn!("window icon: {e}");
        }
        // Windows: the toolbar takes the title bar; the window keeps its buttons over the corner.
        if cfg!(windows) {
            window.set_title_bar(aurea::window::TitleBar::Custom)?;
        }
        let canvas = Canvas::new_preferring_gpu((WIDTH as u32, HEIGHT as u32))?;
        let dark = aurea::platform::prefers_dark().unwrap_or(false);
        // Pages are written for blending in sRGB, as other browsers do.
        canvas.set_blend_space(aurea::render::BlendSpace::Srgb)?;
        canvas.set_background_color(draw::Theme::of(dark).surface);
        let reduced_motion = aurea::platform::is_motion_reduced();
        let id = canvas.id();
        let mut layout = Stack::new(Axis::Column)?;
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
        let setup = (self.factory)(EngineHost {
            sink,
            window: Rc::clone(&window),
            kind,
        });
        #[cfg(feature = "celeris")]
        if let Some(surfaces) = &setup.surfaces {
            surfaces.media().attach(id);
        }
        let (session, writer) = Self::storage(kind);
        let default_profile = match kind {
            WindowKind::Normal => Some(DEFAULT_PROFILE),
            WindowKind::Private | WindowKind::EngineTest => None,
        };
        let shell = Rc::new(RefCell::new(Shell {
            controller: {
                let mut controller = AppController::restore(setup.engine, session, default_profile);
                controller.set_site_zooms(self.registry.borrow().site_zooms().clone());
                controller
            },
            events,
            #[cfg(feature = "celeris")]
            surfaces: setup.surfaces,
            #[cfg(feature = "celeris")]
            screen: Default::default(),
            #[cfg(feature = "celeris")]
            thumbs: Default::default(),
            kind,
            registry: Rc::clone(&self.registry),
            lang: Lang::resolve(self.registry.borrow().settings().language),
            omnibox: TextInput::default(),
            rename: None,
            page_press: None,
            page_modifiers: Default::default(),
            pending_menu_at: None,
            find: None,
            page_focus: false,
            page_composing: false,
            page_key_text: None,
            editing: true,
            ime_area: None,
            menu: None,
            select: None,
            requests: Vec::new(),
            tools: super::devtools::DevTools::new(kind == WindowKind::EngineTest),
            cursor: aurea::CursorIcon::Default,
            known_tabs: None,
            ghosts: Vec::new(),
            next_ghost: 0,
            anim: {
                let mut anim = super::motion::Motion::new();
                anim.set_instant(reduced_motion);
                anim
            },
            notice_dismissed: None,
            downloads: Default::default(),
            images: Default::default(),
            hits: Default::default(),
            mouse: (0.0, 0.0),
            size: (WIDTH as f32, HEIGHT as f32),
            page: Area::default(),
            page_hover: false,
            system_dark: dark,
            page_dark: false,
            reduced_motion,
            tab_scroll: 0.0,
            site_scroll: 0.0,
            open_site: None,
            settings_scroll: 0.0,
            dock_hidden: false,
            page_scroll: 0.0,
            revealed: None,
            viewport_sent: None,
            writer,
            saved_revision: None,
            tip: None,
            damage: None,
            fullscreen: false,
            resizing: false,
            edge_press: None,
            focus: None,
            tab_press: None,
            site_press: None,
            window_press: None,
            details_open: false,
            settings_open: false,
            button_press: None,
            window: Some(Rc::clone(&window)),
            history: HistoryStore::new(kind == WindowKind::Normal),
            suggest_highlight: None,
            suggest_hidden: false,
            icons: IconStore::new(kind == WindowKind::Normal),
        }));

        {
            let mut s = shell.borrow_mut();
            if let Some(input) = open {
                s.command(Command::OpenTab { input: Some(input) });
            }
            // Start typing straight away on a new-tab page.
            s.editing = s
                .controller
                .snapshot()
                .selected_tab()
                .is_some_and(|t| t.state == LoadState::Internal);
            s.saved_revision = Some(s.controller.revision());
        }

        // Native child views can deliver window messages while the shell is
        // busy inside an engine call; those re-entrant calls back off instead
        // of borrowing twice.
        let drawn = Rc::clone(&shell);
        let ime_window = Rc::downgrade(&window);
        let mut ime_sent = None;
        canvas.set_draw_callback(move |ctx| {
            let Ok(mut s) = drawn.try_borrow_mut() else {
                request_canvas_redraw(id);
                return Ok(());
            };
            s.drain_events();
            s.persist();
            #[cfg(feature = "celeris")]
            if let Some(surfaces) = &s.surfaces {
                s.screen.borrow_mut().run_hidden(ctx, &surfaces.media(), (0.0, 0.0))?;
            }
            let result = view::draw(ctx, &mut s);
            #[cfg(feature = "celeris")]
            if let Some(at) = s.screen.borrow().next_frame_at() {
                aurea::render::request_canvas_redraw_at(id, at);
            }
            // Something is still easing or loading: draw again next frame.
            if s.anim.busy() {
                request_canvas_redraw(id);
            }
            // Keep the input method's candidate window at the omnibox caret.
            if let Some(area) = s.ime_area
                && ime_sent != Some(area)
                && let Some(window) = ime_window.upgrade()
            {
                ime_sent = Some(area);
                let _ = window.set_ime_cursor_area(area);
            }
            if let Err(e) = &result {
                log::error!(target: "ui", "draw: {}", e);
            }
            result
        })?;

        let input = Rc::clone(&shell);
        let partial = canvas.clone();
        let app = self.me.clone();
        let cursor_window = Rc::downgrade(&window);
        let shown_cursor = std::cell::Cell::new(aurea::CursorIcon::Default);
        let handle = window.handle();
        window.on_event(move |event| {
            let Ok(mut s) = input.try_borrow_mut() else {
                return;
            };
            if matches!(event, WindowEvent::CloseRequested) {
                s.shut_down();
                drop(s);
                if let Some(app) = app.upgrade() {
                    app.forget(handle);
                }
                return;
            }
            let redraw = s.event(&event) || matches!(event, WindowEvent::Resized { .. });
            let damage = s.take_damage();
            s.persist();
            let requests = std::mem::take(&mut s.requests);
            let cursor = s.cursor;
            drop(s);
            if cursor != shown_cursor.get()
                && let Some(window) = cursor_window.upgrade()
            {
                shown_cursor.set(cursor);
                let _ = window.set_cursor(cursor);
            }
            if redraw {
                match damage {
                    // A hover change repaints only the two controls.
                    Some(area) => partial.invalidate_rect(area.rect()),
                    None => request_canvas_redraw(id),
                }
            }
            if let Some(app) = app.upgrade() {
                for request in requests {
                    match request {
                        Request::Fullscreen(on) => {
                            if let Some(window) = cursor_window.upgrade() {
                                let _ = window.set_fullscreen(on);
                            }
                        }
                        other => app.handle(other),
                    }
                }
            }
        });

        window.show();
        self.windows.borrow_mut().push(BrowserWindow {
            window: Rc::clone(&window),
        });
        Ok(window)
    }

    /// Drops a closed window.
    fn forget(&self, handle: *mut std::ffi::c_void) {
        self.windows
            .borrow_mut()
            .retain(|w| w.window.handle() != handle);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn window_icon_has_a_picture_for_each_size() {
        let icon = super::window_icon().expect("icon decodes");
        let sizes: Vec<u32> = icon.images().iter().map(|image| image.width).collect();
        assert_eq!(sizes, [16, 20, 24, 32, 40, 48, 64, 256]);
    }
}
