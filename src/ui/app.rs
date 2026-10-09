//! The application: its windows, one per profile, and private windows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::sync::Arc;

use aurea::elements::{Orientation, Stack};
use aurea::render::{Canvas, RendererBackend, request_canvas_redraw};
use aurea::{AureaResult, Container, Window, WindowEvent};

use super::draw::{self, Area};
use super::lang::{Lang, Text};
use super::{Shell, claim_shortcuts, view};
use crate::app::{AppController, Command};
use crate::browser::session::Session;
use crate::browser::{DEFAULT_PROFILE, LoadState, ProfileId};
use crate::engine::event_queue;
use crate::storage::SessionWriter;
use crate::storage::registry::Registry;

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 820;
const EVENT_QUEUE: usize = 256;

/// Who a window browses as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Identity {
    /// A profile: its own cookies, storage, history and saved session.
    Profile(ProfileId),
    /// Nothing kept: engine storage is ephemeral and the session unsaved.
    Private,
}

/// Something a window asks the application to do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    OpenProfile(ProfileId),
    NewProfile,
    NewPrivateWindow,
}

/// What an engine factory gets to build an engine for one window.
pub struct EngineHost {
    pub sink: crate::engine::EventSink,
    /// The window native child views attach to.
    pub window: Rc<Window>,
    pub identity: Identity,
}

/// What an engine factory hands back.
pub struct EngineSetup {
    pub engine: Box<dyn crate::engine::Engine>,
    #[cfg(feature = "celeris")]
    pub surfaces: Option<crate::engine::celeris::Surfaces>,
}

pub type EngineFactory = Rc<dyn Fn(EngineHost) -> EngineSetup>;

struct BrowserWindow {
    identity: Identity,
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
        Rc::new_cyclic(|me| Self {
            me: me.clone(),
            factory,
            registry: Rc::new(RefCell::new(registry)),
            lang: Lang::detect(),
            windows: RefCell::new(Vec::new()),
        })
    }

    /// A profile's label: its name, or "Default" for the unnamed default.
    pub fn profile_label(lang: Lang, registry: &Registry, id: ProfileId) -> String {
        registry
            .get(id)
            .map(|p| p.name.clone())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| lang.text(Text::DefaultProfile).to_string())
    }

    pub fn handle(&self, request: Request) {
        log::debug!(target: "ui", "window request: {request:?}");
        let result = match request {
            Request::OpenProfile(id) => self.open_or_focus(Identity::Profile(id)),
            Request::NewProfile => {
                let mut registry = self.registry.borrow_mut();
                let number = registry.profiles().len() + 1;
                let name = self
                    .lang
                    .text(Text::ProfileNumber)
                    .replace("{}", &number.to_string());
                let id = registry.create(&name);
                drop(registry);
                self.open_window(Identity::Profile(id), None).map(|_| ())
            }
            Request::NewPrivateWindow => self.open_window(Identity::Private, None).map(|_| ()),
        };
        if let Err(e) = result {
            log::error!(target: "ui", "could not open a window: {e}");
        }
    }

    fn open_or_focus(&self, identity: Identity) -> AureaResult<()> {
        let open = self
            .windows
            .borrow()
            .iter()
            .find(|w| w.identity == identity)
            .map(|w| Rc::clone(&w.window));
        match open {
            Some(window) => {
                window.show();
                Ok(())
            }
            None => self.open_window(identity, None).map(|_| ()),
        }
    }

    /// The saved session for `identity` and a writer for it; a private
    /// window gets neither.
    fn storage(identity: Identity) -> (Session, Option<SessionWriter>) {
        let Identity::Profile(profile) = identity else {
            return (Session::default(), None);
        };
        let db = crate::paths::metadata_db(profile);
        if let Some(dir) = db.parent()
            && let Err(e) = std::fs::create_dir_all(dir)
        {
            log::error!(target: "storage", "cannot create {}: {e}", dir.display());
            return (Session::default(), None);
        }
        let session = crate::storage::load(&db);
        let writer = SessionWriter::spawn(db)
            .map_err(|e| log::error!(target: "storage", "session writer: {e}"))
            .ok();
        (session, writer)
    }

    fn title(&self, identity: Identity) -> String {
        match identity {
            Identity::Private => format!("Rune — {}", self.lang.text(Text::Private)),
            Identity::Profile(id) if id == DEFAULT_PROFILE => "Rune".to_string(),
            Identity::Profile(id) => {
                let label = Self::profile_label(self.lang, &self.registry.borrow(), id);
                format!("Rune — {label}")
            }
        }
    }

    /// Opens a browser window for `identity`; `open` goes in a new tab.
    pub fn open_window(&self, identity: Identity, open: Option<String>) -> AureaResult<Rc<Window>> {
        let mut window = Window::new(&self.title(identity), WIDTH as i32, HEIGHT as i32)?;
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
        let setup = (self.factory)(EngineHost {
            sink,
            window: Rc::clone(&window),
            identity,
        });
        let (session, writer) = Self::storage(identity);
        let shell = Rc::new(RefCell::new(Shell {
            controller: AppController::restore(setup.engine, session),
            events,
            #[cfg(feature = "celeris")]
            surfaces: setup.surfaces,
            identity,
            registry: Rc::clone(&self.registry),
            lang: self.lang,
            omnibox: String::new(),
            editing: true,
            replace_on_type: false,
            preedit: String::new(),
            ime_area: None,
            menu: None,
            requests: Vec::new(),
            mouse: (0.0, 0.0),
            size: (WIDTH as f32, HEIGHT as f32),
            page: Area::default(),
            scroll: HashMap::new(),
            viewport_sent: None,
            writer,
            saved_revision: None,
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
            let result = view::draw(ctx, &mut s);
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
        let app = self.me.clone();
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
            s.persist();
            let requests = std::mem::take(&mut s.requests);
            drop(s);
            if redraw {
                request_canvas_redraw(id);
            }
            if let Some(app) = app.upgrade() {
                for request in requests {
                    app.handle(request);
                }
            }
        });

        window.show();
        self.windows.borrow_mut().push(BrowserWindow {
            identity,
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
