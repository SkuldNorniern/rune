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
    context: WebContext,
    /// Incognito views: storage is in memory and gone with the window.
    private: bool,
    views: HashMap<TabId, View>,
    bounds: Rect,
}

impl SystemEngine {
    /// `window` hosts the views. Site data goes to the profile's own
    /// folder; with no profile (a private window) nothing is kept.
    pub fn new(window: Rc<Window>, sink: EventSink, profile: Option<ProfileId>) -> Self {
        let dir = profile.map(|p| crate::paths::engine_dir(p, "system"));
        Self::with_data_dir(window, sink, dir)
    }

    /// Site data in `dir`; `None` keeps nothing.
    pub fn with_data_dir(window: Rc<Window>, sink: EventSink, dir: Option<PathBuf>) -> Self {
        Self {
            window,
            sink,
            private: dir.is_none(),
            context: WebContext::new(dir),
            views: HashMap::new(),
            bounds: rect(0, 0, 1, 1),
        }
    }

    fn create_view(&mut self, tab: TabId) {
        let generation = Rc::new(Cell::new(0));
        let (load_sink, load_generation) = (self.sink.clone(), Rc::clone(&generation));
        let (title_sink, title_generation) = (self.sink.clone(), Rc::clone(&generation));
        let popup_sink = self.sink.clone();
        let built = WebViewBuilder::new_with_web_context(&mut self.context)
            .with_bounds(self.bounds)
            .with_visible(false)
            .with_incognito(self.private)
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
            .build_as_child(&*self.window);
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
            devtools: cfg!(debug_assertions),
            ..EngineCapabilities::default()
        }
    }

    fn handle(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::CreateView { tab } => self.create_view(tab),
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

#[cfg(test)]
mod isolation_tests;
