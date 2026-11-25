//! The platform WebView (WebView2, WKWebView, WebKitGTK) through Wry, each
//! tab a native child view of the Aurea window.
//!
//! Wry calls back on the UI thread, so events go out with
//! [`EventSink::post`], which never blocks.

use std::cell::Cell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;

use aurea::Window;
use wry::dpi::{LogicalPosition, LogicalSize};
use wry::{NewWindowResponse, PageLoadEvent, Rect, WebContext, WebView, WebViewBuilder};

use super::{Engine, EngineCapabilities, EngineCommand, EngineEvent, EventSink};
use crate::browser::{ProfileId, TabId};

struct View {
    webview: WebView,
    /// The navigation the view's events are tagged with.
    generation: Rc<Cell<u64>>,
}

pub struct SystemEngine {
    window: Rc<Window>,
    sink: EventSink,
    /// Where each profile's site data goes; `None` uses the profile folders.
    data_root: Option<PathBuf>,
    /// One storage context per profile, made when first needed.
    contexts: HashMap<ProfileId, WebContext>,
    /// For private views: incognito, nothing written.
    private: WebContext,
    views: HashMap<TabId, View>,
    bounds: Rect,
}

impl SystemEngine {
    /// `window` hosts the views. Each view's site data goes to its
    /// profile's own folder; private views keep nothing.
    pub fn new(window: Rc<Window>, sink: EventSink) -> Self {
        Self::with_data_root(window, sink, None)
    }

    /// Profile data under `root/<profile id>` instead of the profile folders.
    pub fn with_data_root(window: Rc<Window>, sink: EventSink, root: Option<PathBuf>) -> Self {
        Self {
            window,
            sink,
            data_root: root,
            contexts: HashMap::new(),
            private: WebContext::new(None),
            views: HashMap::new(),
            bounds: rect(0, 0, 1, 1),
        }
    }

    fn context(&mut self, profile: Option<ProfileId>) -> &mut WebContext {
        let Some(profile) = profile else {
            return &mut self.private;
        };
        let root = self.data_root.clone();
        self.contexts.entry(profile).or_insert_with(|| {
            let dir = match root {
                Some(root) => root.join(profile.get().to_string()),
                None => crate::paths::engine_dir(profile, "system"),
            };
            WebContext::new(Some(dir))
        })
    }

    fn create_view(&mut self, tab: TabId, profile: Option<ProfileId>) {
        let generation = Rc::new(Cell::new(0));
        let (load_sink, load_generation) = (self.sink.clone(), Rc::clone(&generation));
        let (title_sink, title_generation) = (self.sink.clone(), Rc::clone(&generation));
        let popup_sink = self.sink.clone();
        let (start_sink, finish_sink) = (self.sink.clone(), self.sink.clone());
        let (icon_sink, icon_generation) = (self.sink.clone(), Rc::clone(&generation));
        let bounds = self.bounds;
        let window = Rc::clone(&self.window);
        let built = WebViewBuilder::new_with_web_context(self.context(profile))
            .with_bounds(bounds)
            .with_visible(false)
            .with_incognito(profile.is_none())
            .with_devtools(true)
            .with_on_page_load_handler(move |event, url| {
                let generation = load_generation.get();
                match event {
                    PageLoadEvent::Started => {
                        load_sink.post(EngineEvent::NavigationStarted { tab, generation });
                        load_sink.post(EngineEvent::NavigationCommitted {
                            tab,
                            generation,
                            url,
                        });
                    }
                    PageLoadEvent::Finished => {
                        load_sink.post(EngineEvent::NavigationCommitted {
                            tab,
                            generation,
                            url,
                        });
                        load_sink.post(EngineEvent::NavigationFinished { tab, generation });
                    }
                }
            })
            .with_document_title_changed_handler(move |title| {
                let generation = title_generation.get();
                title_sink.post(EngineEvent::TitleChanged {
                    tab,
                    generation,
                    title,
                });
            })
            .with_new_window_req_handler(move |url, _features| {
                popup_sink.post(EngineEvent::OpenTabRequested { tab, url });
                NewWindowResponse::Deny
            })
            // The engine picks a free name in the user's download folder;
            // Rune lists the file instead of the engine's own panel.
            .with_initialization_script_for_main_only(favicon::SCRIPT, true)
            .with_ipc_handler(move |request| {
                if let Some(icon) = favicon::parse(request.body()) {
                    icon_sink.post(EngineEvent::FaviconChanged {
                        tab,
                        generation: icon_generation.get(),
                        icon,
                    });
                }
            })
            .with_download_started_handler(move |url, path| {
                start_sink.post(EngineEvent::DownloadStarted {
                    tab,
                    url,
                    path: path.clone(),
                });
                true
            })
            .with_download_completed_handler(move |url, path, success| {
                finish_sink.post(EngineEvent::DownloadFinished {
                    tab,
                    url,
                    path,
                    success,
                });
            })
            .build_as_child(&parent::Parent(&window));
        match built {
            Ok(webview) => {
                #[cfg(windows)]
                if let Err(e) = super::webview2_keys::forward(&webview, tab, self.sink.clone()) {
                    log::warn!(target: "engine", "browser shortcuts unavailable in pages: {e}");
                }
                self.views.insert(
                    tab,
                    View {
                        webview,
                        generation,
                    },
                );
            }
            Err(e) => {
                log::error!(target: "engine", "WebView for tab {} failed: {}", tab.get(), e);
                self.sink.post(EngineEvent::ViewCrashed { tab });
            }
        }
    }

    fn view(&self, tab: TabId) -> Option<&View> {
        self.views.get(&tab)
    }
}

fn rect(x: i32, y: i32, width: u32, height: u32) -> Rect {
    Rect {
        position: LogicalPosition::new(x, y).into(),
        size: LogicalSize::new(width, height).into(),
    }
}

impl Engine for SystemEngine {
    fn name(&self) -> &'static str {
        "system"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            javascript: true,
            devtools: true,
            ..EngineCapabilities::default()
        }
    }

    fn handle(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::CreateView { tab, profile } => self.create_view(tab, profile),
            EngineCommand::Navigate {
                tab,
                generation,
                url,
            } => {
                let Some(view) = self.view(tab) else {
                    return;
                };
                view.generation.set(generation);
                if let Err(e) = view.webview.load_url(&url) {
                    let message = e.to_string();
                    self.sink.post(EngineEvent::LoadFailed {
                        tab,
                        generation,
                        message,
                    });
                }
            }
            EngineCommand::Stop { tab, generation } => {
                if let Some(view) = self.view(tab) {
                    view.generation.set(generation);
                    let _ = view.webview.evaluate_script("window.stop()");
                }
            }
            EngineCommand::Resize {
                x,
                y,
                width,
                height,
                ..
            } => {
                self.bounds = rect(x, y, width, height);
                for view in self.views.values() {
                    let _ = view.webview.set_bounds(self.bounds);
                }
            }
            EngineCommand::SetVisible { tab, visible } => {
                if let Some(view) = self.view(tab) {
                    let _ = view.webview.set_visible(visible);
                }
            }
            EngineCommand::OpenDevTools { tab } => {
                if let Some(view) = self.view(tab) {
                    view.webview.open_devtools();
                }
            }
            EngineCommand::ReleaseFocus { tab } => {
                if let Some(view) = self.view(tab) {
                    let _ = view.webview.focus_parent();
                }
            }
            EngineCommand::CloseView { tab } => {
                self.views.remove(&tab);
            }
        }
    }
}

mod favicon;
mod parent;
#[cfg(test)]
mod isolation_tests;
