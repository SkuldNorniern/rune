//! Celeris adapter. Celeris is headless: it turns a URL into a display list,
//! and Rune paints that list into its own canvas.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use celeris::rendering::{DisplayList, EstimatedMeasure, TextMeasure, TextStyle};

use super::{Engine, EngineCapabilities, EngineCommand, EngineEvent, EventSink};
use crate::browser::TabId;

mod session;

const DEFAULT_VIEWPORT: (u32, u32) = (1024, 768);
/// Page scripts parse and run recursively; minified code nests deeply.
/// Reserved address space, not memory used up front.
const LOAD_STACK: usize = 64 * 1024 * 1024;

/// Painted output per tab, shared with the UI.
#[derive(Clone, Default)]
pub struct Surfaces(Arc<Mutex<SurfaceState>>);

#[derive(Default)]
struct SurfaceState {
    frames: HashMap<TabId, Arc<DisplayList>>,
    /// The navigation each tab is waiting for. Results for any other are
    /// dropped, which is how stop and superseded loads are handled.
    wanted: HashMap<TabId, u64>,
    committed: HashMap<TabId, u64>,
}

impl Surfaces {
    fn lock(&self) -> MutexGuard<'_, SurfaceState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The latest display list for `tab`.
    pub fn frame(&self, tab: TabId) -> Option<Arc<DisplayList>> {
        self.lock().frames.get(&tab).cloned()
    }
}

pub struct CelerisEngine {
    sink: EventSink,
    surfaces: Surfaces,
    runtime: Arc<tokio::runtime::Runtime>,
    measure: Arc<dyn TextMeasure>,
    viewports: HashMap<TabId, (u32, u32)>,
    views: HashMap<TabId, session::View>,
}

/// Measures text with Aurea in the family Rune paints Celeris pages with,
/// so Celeris places text where it will actually be drawn.
pub struct AureaMeasure {
    family: String,
}

impl AureaMeasure {
    pub fn new(family: &str) -> Self {
        Self {
            family: family.to_string(),
        }
    }
}

/// Font selection shared by page measurement and painting.
pub(crate) fn page_font(style: &TextStyle, fallback: &str) -> aurea::render::Font {
    use aurea::render::{Font, FontWeight};
    let requested = style
        .families
        .first()
        .map(String::as_str)
        .unwrap_or("sans-serif");
    let family = match requested.to_ascii_lowercase().as_str() {
        "sans-serif" | "system-ui" => fallback,
        "serif" => {
            if cfg!(target_os = "windows") {
                "Times New Roman"
            } else if cfg!(target_os = "macos") {
                "Times"
            } else {
                "Noto Serif"
            }
        }
        "monospace" => {
            if cfg!(target_os = "windows") {
                "Consolas"
            } else if cfg!(target_os = "macos") {
                "Menlo"
            } else {
                "DejaVu Sans Mono"
            }
        }
        _ => requested,
    };
    Font::new(family, style.size).with_weight(if style.weight >= 600 {
        FontWeight::Bold
    } else {
        FontWeight::Normal
    })
}

impl TextMeasure for AureaMeasure {
    fn width(&self, text: &str, font_size: f32) -> f32 {
        let font = aurea::render::Font::new(&self.family, font_size);
        aurea::render::measure_text(text, &font)
            .map(|m| m.width)
            .unwrap_or_else(|_| EstimatedMeasure.width(text, font_size))
    }

    fn width_styled(&self, text: &str, style: &TextStyle) -> f32 {
        let font = page_font(style, &self.family);
        aurea::render::measure_text(text, &font)
            .map(|m| m.width)
            .unwrap_or_else(|_| EstimatedMeasure.width(text, style.size))
    }
}

impl CelerisEngine {
    /// `measure` is how wide text will be when Rune paints it.
    pub fn new(sink: EventSink, measure: Arc<dyn TextMeasure>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("celeris-io")
            .enable_all()
            .build()?;
        Ok(Self {
            sink,
            surfaces: Surfaces::default(),
            runtime: Arc::new(runtime),
            measure,
            viewports: HashMap::new(),
            views: HashMap::new(),
        })
    }

    pub fn surfaces(&self) -> Surfaces {
        self.surfaces.clone()
    }

    fn ensure_view(&mut self, tab: TabId) -> std::io::Result<()> {
        if self.views.get(&tab).is_some_and(|view| !view.is_closed()) {
            return Ok(());
        }
        let viewport = self
            .viewports
            .get(&tab)
            .copied()
            .unwrap_or(DEFAULT_VIEWPORT);
        let context = LoadContext {
            runtime: Arc::clone(&self.runtime),
            sink: self.sink.clone(),
            surfaces: self.surfaces.clone(),
            measure: Arc::clone(&self.measure),
        };
        let view = session::View::spawn(context, tab, viewport)?;
        self.views.insert(tab, view);
        Ok(())
    }

    fn navigate(&mut self, tab: TabId, generation: u64, url: String) {
        self.surfaces.lock().wanted.insert(tab, generation);
        let result = self.ensure_view(tab).and_then(|()| {
            self.views
                .get_mut(&tab)
                .ok_or_else(|| std::io::Error::other("page worker unavailable"))?
                .navigate(generation, url)
        });
        if let Err(error) = result {
            self.sink.post(EngineEvent::LoadFailed {
                tab,
                generation,
                message: error.to_string(),
            });
        }
    }
}

/// Shared services; each view owns its documents on one dedicated thread.
struct LoadContext {
    runtime: Arc<tokio::runtime::Runtime>,
    sink: EventSink,
    surfaces: Surfaces,
    measure: Arc<dyn TextMeasure>,
}

impl Engine for CelerisEngine {
    fn name(&self) -> &'static str {
        "celeris"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            javascript: true,
            ..EngineCapabilities::default()
        }
    }

    fn handle(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::CreateView { tab, .. } => {
                self.viewports.entry(tab).or_insert(DEFAULT_VIEWPORT);
                if self.ensure_view(tab).is_err() {
                    self.sink.post(EngineEvent::ViewCrashed { tab });
                }
            }
            EngineCommand::Navigate {
                tab,
                generation,
                url,
            } => self.navigate(tab, generation, url),
            EngineCommand::Stop { tab, .. } => {
                self.surfaces.lock().wanted.remove(&tab);
                if let Some(view) = self.views.get(&tab) {
                    view.stop();
                }
            }
            EngineCommand::Resize {
                tab, width, height, ..
            } => {
                let viewport = (width.max(1), height.max(1));
                self.viewports.insert(tab, viewport);
                if let Some(view) = self.views.get(&tab) {
                    view.resize(viewport);
                }
            }
            EngineCommand::SetVisible { .. }
            | EngineCommand::ReleaseFocus { .. }
            | EngineCommand::OpenDevTools { .. } => {}
            EngineCommand::CloseView { tab } => {
                self.viewports.remove(&tab);
                // Clear publication permission before signalling the worker.
                let mut state = self.surfaces.lock();
                state.frames.remove(&tab);
                state.wanted.remove(&tab);
                state.committed.remove(&tab);
                drop(state);
                self.views.remove(&tab);
            }
        }
    }
}
