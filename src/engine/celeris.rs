//! Celeris adapter. Celeris is headless: it turns a URL into a display list,
//! and Rune paints that list into its own canvas.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use celeris::rendering::{DisplayList, EstimatedMeasure, TextMeasure, TextStyle};

use super::{Engine, EngineCapabilities, EngineCommand, EngineEvent, EventSink};
use crate::browser::TabId;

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
    let requested = style.families.first().map(String::as_str).unwrap_or("sans-serif");
    let family = match requested.to_ascii_lowercase().as_str() {
        "sans-serif" | "system-ui" => fallback,
        "serif" => {
            if cfg!(target_os = "windows") { "Times New Roman" }
            else if cfg!(target_os = "macos") { "Times" }
            else { "Noto Serif" }
        }
        "monospace" => {
            if cfg!(target_os = "windows") { "Consolas" }
            else if cfg!(target_os = "macos") { "Menlo" }
            else { "DejaVu Sans Mono" }
        }
        _ => requested,
    };
    Font::new(family, style.size).with_weight(
        if style.weight >= 600 { FontWeight::Bold } else { FontWeight::Normal }
    )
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
        })
    }

    pub fn surfaces(&self) -> Surfaces {
        self.surfaces.clone()
    }

    fn navigate(&mut self, tab: TabId, generation: u64, url: String) {
        self.surfaces.lock().wanted.insert(tab, generation);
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
        let spawned = std::thread::Builder::new()
            .name(format!("celeris-load-{}", tab.get()))
            .stack_size(LOAD_STACK)
            .spawn(move || load(&context, tab, generation, &url, viewport));
        if let Err(e) = spawned {
            self.sink.send(EngineEvent::LoadFailed {
                tab,
                generation,
                message: format!("could not start loader: {e}"),
            });
        }
    }
}

/// Runs on its own thread: `celeris::Browser` is not `Send`, so each load
/// owns one and drives it on the shared runtime with `block_on`.
/// What a load thread shares with the engine.
struct LoadContext {
    runtime: Arc<tokio::runtime::Runtime>,
    sink: EventSink,
    surfaces: Surfaces,
    measure: Arc<dyn TextMeasure>,
}

fn load(
    context: &LoadContext,
    tab: TabId,
    generation: u64,
    url: &str,
    (width, height): (u32, u32),
) {
    context
        .sink
        .send(EngineEvent::NavigationStarted { tab, generation });
    let config = celeris::BrowserConfig {
        headless: false,
        debug: false,
        enable_javascript: true,
    };
    let mut browser = match celeris::Browser::new(config) {
        Ok(b) => b,
        Err(e) => {
            let message = e.to_string();
            context.sink.send(EngineEvent::LoadFailed {
                tab,
                generation,
                message,
            });
            return;
        }
    };
    browser.set_viewport_size(width, height);
    browser.set_text_measure(Arc::clone(&context.measure));
    let (console_tx, console_rx) = std::sync::mpsc::channel();
    browser.set_console_log_sender(console_tx);
    let result = context.runtime.block_on(browser.load_url(url));
    for (level, message) in console_rx.try_iter() {
        context.sink.send(EngineEvent::Console {
            tab,
            level,
            message,
        });
    }
    let display_list = match result {
        Ok((display_list, _text)) => display_list,
        Err(e) => {
            let message = e.to_string();
            context.sink.send(EngineEvent::LoadFailed {
                tab,
                generation,
                message,
            });
            return;
        }
    };
    {
        let mut state = context.surfaces.lock();
        if state.wanted.get(&tab) != Some(&generation) {
            return;
        }
        state.frames.insert(tab, Arc::new(display_list));
    }
    context.sink.send(EngineEvent::NavigationCommitted {
        tab,
        generation,
        url: url.to_string(),
    });
    if let Some(title) = browser.title() {
        let title = title.to_string();
        context.sink.send(EngineEvent::TitleChanged {
            tab,
            generation,
            title,
        });
    }
    context.sink.send(EngineEvent::FrameReady { tab });
    context
        .sink
        .send(EngineEvent::NavigationFinished { tab, generation });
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
            }
            EngineCommand::Navigate {
                tab,
                generation,
                url,
            } => self.navigate(tab, generation, url),
            EngineCommand::Stop { tab, .. } => {
                // The fetch keeps running; its result is dropped.
                self.surfaces.lock().wanted.remove(&tab);
            }
            EngineCommand::Resize {
                tab, width, height, ..
            } => {
                // Applies from the next load; Celeris cannot re-layout in place yet.
                self.viewports.insert(tab, (width.max(1), height.max(1)));
            }
            EngineCommand::SetVisible { .. }
            | EngineCommand::ReleaseFocus { .. }
            | EngineCommand::OpenDevTools { .. } => {}
            EngineCommand::CloseView { tab } => {
                self.viewports.remove(&tab);
                let mut state = self.surfaces.lock();
                state.frames.remove(&tab);
                state.wanted.remove(&tab);
            }
        }
    }
}
