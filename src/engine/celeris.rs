//! Celeris adapter. Celeris is headless: it turns a URL into a display list,
//! and Rune paints that list into its own canvas.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use celeris::rendering::{DisplayList, EstimatedMeasure, FontLine, TextMeasure, TextStyle};

use super::{Engine, EngineCapabilities, EngineCommand, EngineEvent, EventSink};
use crate::browser::{ProfileId, TabId};
use crate::paths::engine_dir;

#[cfg(test)]
mod input_tests;
#[cfg(test)]
mod leak_tests;
mod icon;
pub mod canvas;
pub mod media;
pub mod picture;
mod session;
#[cfg(test)]
pub(crate) use session::decode_images;

const DEFAULT_VIEWPORT: (u32, u32) = (1024, 768);
/// Page scripts parse and run recursively; minified code nests deeply.
/// Reserved address space, not memory used up front.
/// The language of the engine's own strings on every page (a BCP 47 tag).
static PAGE_LANGUAGE: std::sync::RwLock<&'static str> = std::sync::RwLock::new("en-US");

/// Sets the language the engine's own strings use on pages opened from now on.
pub fn set_page_language(tag: &'static str) {
    if let Ok(mut language) = PAGE_LANGUAGE.write() {
        *language = tag;
    }
}

/// The language set by [`set_page_language`].
pub(crate) fn page_language() -> &'static str {
    PAGE_LANGUAGE.read().map_or("en-US", |language| *language)
}

/// Stack for threads that run engine code (page workers, runtime workers, tests).
pub(crate) const LOAD_STACK: usize = 64 * 1024 * 1024;

/// Painted output per tab, shared with the UI.
#[derive(Clone, Default)]
pub struct Surfaces(Arc<Mutex<SurfaceState>>);

#[derive(Default)]
struct SurfaceState {
    /// The players of the pages' video and sound.
    media: Arc<media::Media>,
    frames: HashMap<TabId, Arc<DisplayList>>,
    /// The navigation each tab is waiting for. Results for any other are
    /// dropped, which is how stop and superseded loads are handled.
    wanted: HashMap<TabId, u64>,
    committed: HashMap<TabId, u64>,
    /// Tabs not on screen keep their document but no display list; showing
    /// one lays it out again.
    hidden: std::collections::HashSet<TabId>,
    /// Each page's decoded images.
    images: HashMap<TabId, Arc<PageImages>>,
    /// Each page's vertical scroll offset, published with its frame.
    scrolls: HashMap<TabId, f32>,
    /// Each page's zoom factor; pages without one are at 1.
    zooms: HashMap<TabId, f32>,
    /// Whether pages prefer a dark colour scheme; new navigations start from it.
    prefers_dark: bool,
    /// The CSS cursor under the pointer, per tab.
    cursors: HashMap<TabId, String>,
    /// The focused element's box in page coordinates, per tab, while one has focus.
    carets: HashMap<TabId, [f32; 4]>,
    /// The colour the page asks its window to take (theme-color, else its background), per tab.
    colours: HashMap<TabId, (u8, u8, u8)>,
    /// The tabs the developer tools look at.
    inspected: std::collections::HashSet<TabId>,
}

/// A page's decoded images, by source as written in the page.
pub type PageImages = HashMap<String, Arc<PageImage>>;

/// One decoded page image.
pub enum PageImage {
    Raster(aurea::render::Image),
    Vector(picture::Picture),
    /// A file that is no image this browser can read; kept so it is not tried again.
    Broken,
}

impl PageImage {
    /// Decodes an image file: PNG, JPEG, GIF or SVG.
    pub fn decode(data: &[u8], max_bytes: usize) -> Option<Self> {
        Self::decode_inside(data, 0, &mut { max_bytes })
    }

    /// Decodes a picture that `depth` others hold, which may take `room` bytes of pixels.
    pub(super) fn decode_inside(data: &[u8], depth: usize, room: &mut usize) -> Option<Self> {
        if let Ok(decoded) = aurea::window::clipboard::ClipboardImage::decode(data, *room) {
            // The outermost picture has all of the room to itself.
            if depth > 0 {
                *room = room.checked_sub(decoded.rgba.len())?;
            }
            return Some(PageImage::Raster(aurea::render::Image::new((decoded.width, decoded.height), decoded.rgba)));
        }
        let text = std::str::from_utf8(data.get(..data.len().min(*room))?).ok()?;
        text.contains("<svg").then(|| picture::Picture::read(text, true, depth, room)).flatten().map(PageImage::Vector)
    }

    /// Decodes a `mask-image` file. Only its shape matters, so its own fills
    /// are replaced by `currentColor`, which takes the box's background.
    /// Raster masks are not drawn.
    pub fn decode_mask(data: &[u8], max_bytes: usize) -> Option<Self> {
        if let Ok(decoded) = aurea::window::clipboard::ClipboardImage::decode(data, max_bytes) {
            return Some(PageImage::Raster(aurea::render::Image::new((decoded.width, decoded.height), decoded.rgba)));
        }
        let text = std::str::from_utf8(data.get(..data.len().min(max_bytes))?).ok()?;
        text.contains("<svg")
            .then(|| aurea::render::VectorImage::parse_approximate(&svg_for_aurea(&mask_markup(text))).ok())
            .flatten()
            .map(|shapes| PageImage::Vector(shapes.into()))
    }
}

/// SVG text that aurea can draw. Aurea paints the contents of `<defs>` and
/// `<clipPath>` as if they were drawn, so those blocks are removed (they are
/// never painted directly). It cannot draw paint servers either: a `url(#id)`
/// gradient becomes the average of its colours, and a pattern black.
pub fn svg_for_aurea(svg: &str) -> String {
    const NEVER_PAINTED: [&str; 9] = ["defs", "clipPath", "mask", "symbol", "pattern", "linearGradient", "radialGradient", "filter", "marker"];
    let mut out = svg.to_string();
    let averages = gradient_averages(svg);
    let paint = |reference: &str| {
        let id = reference.trim_matches(|c: char| matches!(c, ')' | '"' | '\'' | '#' | ' '));
        averages.get(id).cloned().unwrap_or_else(|| "#000".to_string())
    };
    for name in NEVER_PAINTED {
        let open = format!("<{name}");
        let close = format!("</{name}>");
        while let Some(at) = out.find(&open) {
            let after = out[at + open.len()..].chars().next();
            if !matches!(after, Some(c) if c.is_whitespace() || c == '>' || c == '/') {
                break;
            }
            let Some(tag_end) = out[at..].find('>').map(|e| at + e) else {
                break;
            };
            let end = if out[..tag_end].ends_with('/') {
                tag_end + 1
            } else {
                match out[tag_end..].find(&close) {
                    Some(e) => tag_end + e + close.len(),
                    None => break,
                }
            };
            out.replace_range(at..end, "");
        }
    }
    for quote in [b'"', b'\''] {
        let quote = quote as char;
        for prefix in ["fill=", "stroke="] {
            let pattern = format!("{prefix}{quote}url(");
            while let Some(at) = out.find(&pattern) {
                let Some(close) = out[at + pattern.len()..].find(quote) else {
                    break;
                };
                let end = at + pattern.len() + close + 1;
                let color = paint(&out[at + pattern.len()..end - 1]);
                out.replace_range(at..end, &format!("{prefix}{quote}{color}{quote}"));
            }
        }
        // The same paint in a style attribute: `style="fill:url(#g)"` becomes `style="fill:#000"`.
        let style = format!("style={quote}fill:url(");
        while let Some(at) = out.find(&style) {
            let value_start = at + "style=".len() + 1;
            let Some(close) = out[value_start..].find(quote) else {
                break;
            };
            let value_end = value_start + close;
            let value = out[value_start..value_end].to_string();
            let Some(paren) = value.find(')') else {
                break;
            };
            out.replace_range(value_start..value_end, &format!("fill:{}{}", paint(&value["fill:url(".len()..paren]), &value[paren + 1..]));
        }
    }
    out
}

/// The average stop colour of each gradient in an SVG file, by id.
fn gradient_averages(svg: &str) -> HashMap<String, String> {
    let attribute = |tag: &str, name: &str| -> Option<String> {
        let at = tag.find(&format!("{name}="))? + name.len() + 1;
        let quote = tag[at..].chars().next().filter(|c| matches!(c, '"' | '\''))?;
        let rest = &tag[at + 1..];
        Some(rest[..rest.find(quote)?].to_string())
    };
    let stop_color = |tag: &str| {
        attribute(tag, "stop-color").or_else(|| {
            let style = attribute(tag, "style")?;
            let value = &style[style.find("stop-color:")? + "stop-color:".len()..];
            Some(value.split(';').next()?.trim().to_string())
        })
    };
    let mut out = HashMap::new();
    let mut open: Option<(String, Vec<[u32; 3]>)> = None;
    for tag in svg.split('<').skip(1) {
        let name = tag.split(|c: char| c.is_whitespace() || c == '>' || c == '/').next().unwrap_or("");
        if name.ends_with("Gradient") && !name.is_empty() {
            open = attribute(tag, " id").map(|id| (id, Vec::new()));
        } else if name == "stop"
            && let Some((_, colors)) = &mut open
            && let Some((r, g, b, _)) = stop_color(tag).and_then(|c| celeris::css_color(&c))
        {
            colors.push([r.into(), g.into(), b.into()]);
        } else if tag.starts_with("/linearGradient") || tag.starts_with("/radialGradient") {
            if let Some((id, colors)) = open.take().filter(|(_, colors)| !colors.is_empty()) {
                let mean = |i: usize| colors.iter().map(|c| c[i]).sum::<u32>() / colors.len() as u32;
                out.insert(id, format!("#{:02x}{:02x}{:02x}", mean(0), mean(1), mean(2)));
            }
        }
    }
    out
}

/// A raster mask's pixels as `color` through the image's alpha: the shape is
/// the mask's alpha, and its own colours are ignored, as with CSS masks.
pub fn tint_mask(image: &aurea::render::Image, color: [u8; 4]) -> aurea::render::Image {
    let mut rgba = Vec::with_capacity(image.data.len());
    for texel in image.data.chunks_exact(4) {
        let alpha = (texel[3] as u32 * color[3] as u32 / 255) as u8;
        rgba.extend_from_slice(&[color[0], color[1], color[2], alpha]);
    }
    aurea::render::Image::new((image.width, image.height), rgba)
}

/// Key of a `mask-image` in [`PageImages`], apart from the same URL as an `<img>`.
pub fn mask_key(url: &str) -> String {
    format!("mask:{url}")
}

/// SVG text with every `fill` attribute removed and `fill="currentColor"` on the root.
fn mask_markup(svg: &str) -> String {
    let mut out = String::with_capacity(svg.len() + 24);
    let mut rest = svg;
    while let Some(at) = rest.find(" fill=") {
        let after = &rest[at + " fill=".len()..];
        let Some(quote) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            break;
        };
        let Some(end) = after[1..].find(quote) else {
            break;
        };
        out.push_str(&rest[..at]);
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    match out.find("<svg") {
        Some(at) => {
            let insert = at + "<svg".len();
            out.insert_str(insert, " fill=\"currentColor\"");
            out
        }
        None => out,
    }
}

impl SurfaceState {
    /// Keeps `frame` as `tab`'s picture unless the tab is hidden. Returns
    /// whether it was kept.
    fn publish(&mut self, tab: TabId, frame: DisplayList, scroll: f32, caret: Option<[f32; 4]>, colour: Option<(u8, u8, u8)>) -> bool {
        if self.hidden.contains(&tab) {
            self.frames.remove(&tab);
            return false;
        }
        self.frames.insert(tab, Arc::new(frame));
        self.scrolls.insert(tab, scroll);
        match colour {
            Some(rgb) => self.colours.insert(tab, rgb),
            None => self.colours.remove(&tab),
        };
        match caret {
            Some(rect) => self.carets.insert(tab, rect),
            None => self.carets.remove(&tab),
        };
        true
    }
}

impl Surfaces {
    fn lock(&self) -> MutexGuard<'_, SurfaceState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The players of the pages' video and sound.
    pub fn media(&self) -> Arc<media::Media> {
        Arc::clone(&self.lock().media)
    }

    /// The latest display list for `tab`.
    fn inspected(&self, tab: TabId) -> bool {
        self.lock().inspected.contains(&tab)
    }

    pub fn frame(&self, tab: TabId) -> Option<Arc<DisplayList>> {
        self.lock().frames.get(&tab).cloned()
    }

    /// The decoded images of `tab`'s page.
    pub fn images(&self, tab: TabId) -> Option<Arc<PageImages>> {
        self.lock().images.get(&tab).cloned()
    }

    /// The zoom factor of `tab`'s page; 1 when it was never changed.
    pub fn zoom(&self, tab: TabId) -> f32 {
        self.lock().zooms.get(&tab).copied().unwrap_or(1.0)
    }

    /// Whether pages prefer a dark colour scheme.
    pub fn prefers_dark(&self) -> bool {
        self.lock().prefers_dark
    }

    /// The vertical scroll offset of `tab`'s document, in page pixels, as of its latest frame.
    pub fn scroll(&self, tab: TabId) -> Option<f32> {
        self.lock().scrolls.get(&tab).copied()
    }

    /// The focused element's box `[x, y, width, height]` in page coordinates on `tab`'s page, if any.
    pub fn caret(&self, tab: TabId) -> Option<[f32; 4]> {
        self.lock().carets.get(&tab).copied()
    }

    /// The colour `tab`'s page asks its window to take, as of its latest frame.
    pub fn colour(&self, tab: TabId) -> Option<(u8, u8, u8)> {
        self.lock().colours.get(&tab).copied()
    }

    /// The CSS cursor (such as "pointer", or "auto") under the pointer on `tab`'s page.
    pub fn cursor(&self, tab: TabId) -> Option<String> {
        self.lock().cursors.get(&tab).cloned()
    }
}

pub struct CelerisEngine {
    sink: EventSink,
    surfaces: Surfaces,
    runtime: Arc<tokio::runtime::Runtime>,
    measure: Arc<dyn TextMeasure>,
    viewports: HashMap<TabId, (u32, u32)>,
    /// Whose cookies and cache each tab uses; `None` is private.
    profiles: HashMap<TabId, Option<ProfileId>>,
    /// Private tabs of this window share one network, gone with the window.
    private: celeris::Network,
    views: HashMap<TabId, session::View>,
    /// Page threads still running, for leak checks.
    live: Arc<std::sync::atomic::AtomicUsize>,
}

/// One network per profile for the whole process, so every window and tab
/// of a profile shares cookies, cache and connections.
fn profile_network(profile: ProfileId) -> celeris::Network {
    static NETWORKS: std::sync::OnceLock<Mutex<HashMap<ProfileId, celeris::Network>>> =
        std::sync::OnceLock::new();
    NETWORKS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(profile)
        .or_insert_with(|| celeris::Network::with_indexed_db_dir(engine_dir(profile, "celeris").join("indexeddb")))
        .clone()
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

/// The font a style's lines are measured by, web fonts included.
pub(crate) fn page_font(style: &TextStyle, fallback: &str) -> aurea::render::Font {
    let has = |family: &str| installed_family(family, fallback).is_some();
    match celeris::fonts::first_font(&style.families, has) {
        Some(web) => styled(web, style),
        None => styled(system_family(style, fallback), style),
    }
}

/// The first family the system has, generic names mapped to real ones.
fn system_family<'f>(style: &'f TextStyle, fallback: &'f str) -> &'f str {
    style.families.iter().find_map(|requested| installed_family(requested, fallback)).unwrap_or(fallback)
}

fn styled(family: &str, style: &TextStyle) -> aurea::render::Font {
    use aurea::render::{Font, FontStyle, FontWeight};
    let font = Font::new(family, style.size).weight(FontWeight::from_number(style.weight));
    if style.italic { font.style(FontStyle::Italic) } else { font }
}

/// Font selection shared by page measurement and painting: hands `each` every part of the text
/// with the font that draws it, and whether more parts follow.
pub(crate) fn page_text<E>(text: &str, style: &TextStyle, fallback: &str, mut each: impl FnMut(&str, &aurea::render::Font, bool) -> Result<(), E>) -> Result<(), E> {
    if !celeris::fonts::has_web_font(&style.families) {
        return each(text, &styled(system_family(style, fallback), style), false);
    }
    let pieces = celeris::fonts::pieces(text, &style.families, |family| installed_family(family, fallback).is_some());
    let last = pieces.len().saturating_sub(1);
    for (at, piece) in pieces.iter().enumerate() {
        let family = piece.font.unwrap_or_else(|| system_family(style, fallback));
        each(&piece.text, &styled(family, style), at < last)?;
    }
    Ok(())
}

/// A family name the platform's fonts can serve, for a CSS family name. The generic names
/// map to what other browsers use on the platform, so text takes the room pages expect.
fn installed_family<'f>(requested: &'f str, fallback: &'f str) -> Option<&'f str> {
    let requested = requested.trim();
    let windows = cfg!(target_os = "windows");
    let choose = |on_windows: &'static str, mac: &'static str, other: &'static str| {
        Some(if windows { on_windows } else if cfg!(target_os = "macos") { mac } else { other })
    };
    match requested.to_ascii_lowercase().as_str() {
        "system-ui" | "-apple-system" | "blinkmacsystemfont" | "ui-sans-serif" | "segoe ui" => Some(fallback),
        "sans-serif" | "arial" | "helvetica" | "helvetica neue" => choose("Arial", "Helvetica", "Noto Sans"),
        "serif" | "ui-serif" | "times" | "times new roman" => choose("Times New Roman", "Times", "Noto Serif"),
        "monospace" | "ui-monospace" => choose("Consolas", "Menlo", "DejaVu Sans Mono"),
        "courier" | "courier new" => choose("Courier New", "Courier New", "DejaVu Sans Mono"),
        "georgia" | "consolas" | "verdana" | "tahoma" | "calibri" | "cambria" | "candara" | "trebuchet ms" | "comic sans ms" | "impact" | "malgun gothic" | "segoe ui emoji"
        | "segoe ui symbol" | "lucida console"
            if windows =>
        {
            Some(requested)
        }
        "menlo" | "monaco" | "georgia" | "verdana" if cfg!(target_os = "macos") => Some(requested),
        _ => None,
    }
}

impl TextMeasure for AureaMeasure {
    fn width(&self, text: &str, font_size: f32) -> f32 {
        let font = aurea::render::Font::new(&self.family, font_size);
        aurea::render::measure_text(text, &font)
            .map(|m| m.width)
            .unwrap_or_else(|_| EstimatedMeasure.width(text, font_size))
    }

    fn width_styled(&self, text: &str, style: &TextStyle) -> f32 {
        let mut width = 0.0;
        page_text(text, style, &self.family, |part, font, _| {
            aurea::render::measure_text(part, font).map(|m| width += m.width)
        })
        .map_or_else(|_| EstimatedMeasure.width(text, style.size), |()| width)
    }

    fn add_font(&self, name: &str, data: Vec<u8>) -> bool {
        // The file is a stranger's: whatever it does to the reader, the page goes on without it.
        let taken = std::panic::catch_unwind(|| aurea::render::fonts::register(data));
        matches!(taken, Ok(Ok(families)) if families.iter().any(|family| family == name))
    }

    fn font_line(&self, style: &TextStyle) -> FontLine {
        // Whole pixels, as other browsers count them, so lines fall where pages expect.
        aurea::render::font_metrics(&page_font(style, &self.family)).map_or_else(
            |_| FontLine::estimated(style.size),
            |m| {
                let (ascent, descent) = (m.ascent.round(), m.descent.round());
                FontLine { ascent, descent, height: ascent + descent + m.line_gap.round() }
            },
        )
    }
}

impl CelerisEngine {
    /// `measure` is how wide text will be when Rune paints it.
    pub fn new(sink: EventSink, measure: Arc<dyn TextMeasure>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("celeris-io")
            .thread_stack_size(LOAD_STACK)
            .enable_all()
            .build()?;
        Ok(Self {
            sink,
            surfaces: Surfaces::default(),
            runtime: Arc::new(runtime),
            measure,
            viewports: HashMap::new(),
            profiles: HashMap::new(),
            private: celeris::Network::new(),
            views: HashMap::new(),
            live: Arc::default(),
        })
    }

    pub fn surfaces(&self) -> Surfaces {
        self.surfaces.clone()
    }

    /// Page threads still running; closed tabs' threads end soon after.
    pub fn live_pages(&self) -> usize {
        self.live.load(std::sync::atomic::Ordering::SeqCst)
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
        let network = match self.profiles.get(&tab).copied().flatten() {
            Some(profile) => profile_network(profile),
            None => self.private.clone(),
        };
        let context = LoadContext {
            runtime: Arc::clone(&self.runtime),
            network,
            sink: self.sink.clone(),
            surfaces: self.surfaces.clone(),
            measure: Arc::clone(&self.measure),
            live: Arc::clone(&self.live),
        };
        let view = session::View::spawn(context, tab, viewport)?;
        self.views.insert(tab, view);
        Ok(())
    }

    fn navigate(&mut self, tab: TabId, generation: u64, url: String, post: Option<super::FormPost>) {
        self.surfaces.lock().wanted.insert(tab, generation);
        let result = self.ensure_view(tab).and_then(|()| {
            self.views
                .get_mut(&tab)
                .ok_or_else(|| std::io::Error::other("Page worker unavailable. / 페이지 작업자를 사용할 수 없습니다."))?
                .navigate(generation, url, post)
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
    network: celeris::Network,
    sink: EventSink,
    surfaces: Surfaces,
    measure: Arc<dyn TextMeasure>,
    live: Arc<std::sync::atomic::AtomicUsize>,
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
            EngineCommand::CreateView { tab, profile } => {
                self.viewports.entry(tab).or_insert(DEFAULT_VIEWPORT);
                if self.profiles.insert(tab, profile) != Some(profile) {
                    // A view of another profile must not keep this one's state.
                    self.views.remove(&tab);
                }
                if self.ensure_view(tab).is_err() {
                    self.sink.post(EngineEvent::ViewCrashed { tab });
                }
            }
            EngineCommand::Navigate {
                tab,
                generation,
                url,
                post,
            } => self.navigate(tab, generation, url, post),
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
            EngineCommand::SetVisible { tab, visible } => {
                let mut state = self.surfaces.lock();
                if visible {
                    state.hidden.remove(&tab);
                    drop(state);
                    if let Some(view) = self.views.get(&tab) {
                        view.redraw();
                    }
                } else {
                    state.hidden.insert(tab);
                    state.frames.remove(&tab);
                }
            }
            EngineCommand::ReleaseFocus { .. }
            | EngineCommand::OpenDevTools { .. } => {}
            EngineCommand::Inspect { tab, ask } => {
                if let crate::engine::inspect::InspectAsk::Open(open) = ask {
                    let mut state = self.surfaces.lock();
                    if open { state.inspected.insert(tab) } else { state.inspected.remove(&tab) };
                }
                if let Some(view) = self.views.get(&tab) {
                    view.inspect(ask);
                }
            }
            EngineCommand::PageControl { tab, node, action } => {
                if let Some(view) = self.views.get(&tab) {
                    view.control(node, action);
                }
            }
            EngineCommand::PagePointerDown { tab, x, y, button, clicks } => {
                if let Some(view) = self.views.get(&tab) {
                    view.pointer_down(x, y, button, clicks);
                }
            }
            EngineCommand::PagePointerUp { tab, x, y, button } => {
                if let Some(view) = self.views.get(&tab) {
                    view.pointer_up(x, y, button);
                }
            }
            EngineCommand::PageContextMenu { tab, x, y } => {
                if let Some(view) = self.views.get(&tab) {
                    view.context_menu(x, y);
                }
            }
            EngineCommand::PageModifiers { tab, modifiers } => {
                if let Some(view) = self.views.get(&tab) {
                    view.modifiers(modifiers);
                }
            }
            EngineCommand::PagePointerMove { tab, x, y } => {
                if let Some(view) = self.views.get(&tab) {
                    view.pointer_move(x, y);
                }
            }
            EngineCommand::PagePrefersDark { dark } => {
                self.surfaces.lock().prefers_dark = dark;
                for view in self.views.values() {
                    view.prefers_dark(dark);
                }
            }
            EngineCommand::ForgetCached { tab, url } => {
                let network = match self.profiles.get(&tab).copied().flatten() {
                    Some(profile) => profile_network(profile),
                    None => self.private.clone(),
                };
                self.runtime.spawn(async move { network.forget(&url).await });
            }
            EngineCommand::PageZoom { tab, factor } => {
                let factor = if factor.is_finite() { factor.clamp(0.25, 5.0) } else { 1.0 };
                self.surfaces.lock().zooms.insert(tab, factor);
                if let Some(view) = self.views.get(&tab) {
                    view.zoom(factor);
                }
            }
            EngineCommand::PageWheel { tab, x, y, dy } => {
                if let Some(view) = self.views.get(&tab) {
                    view.wheel(x, y, dy);
                }
            }
            EngineCommand::PageScroll { tab, dy } => {
                if let Some(view) = self.views.get(&tab) {
                    view.scroll(dy);
                }
            }
            EngineCommand::PageKey {
                tab,
                key,
                code,
                modifiers,
                pressed,
            } => {
                if let Some(view) = self.views.get(&tab) {
                    view.key(key, code, modifiers, pressed);
                }
            }
            EngineCommand::PageSelectChoose { tab, index } => {
                if let Some(view) = self.views.get(&tab) {
                    view.select_choose(index);
                }
            }
            EngineCommand::PageText { tab, text } => {
                if let Some(view) = self.views.get(&tab) {
                    view.text(text);
                }
            }
            EngineCommand::PageComposition { tab, composition } => {
                if let Some(view) = self.views.get(&tab) {
                    view.composition(composition);
                }
            }
            EngineCommand::CloseView { tab } => {
                self.viewports.remove(&tab);
                self.profiles.remove(&tab);
                // Clear publication permission before signalling the worker.
                let mut state = self.surfaces.lock();
                state.frames.remove(&tab);
                state.wanted.remove(&tab);
                state.committed.remove(&tab);
                state.hidden.remove(&tab);
                state.images.remove(&tab);
                state.scrolls.remove(&tab);
                state.zooms.remove(&tab);
                state.cursors.remove(&tab);
                state.carets.remove(&tab);
                state.colours.remove(&tab);
                drop(state);
                self.views.remove(&tab);
            }
        }
    }
}

#[cfg(test)]
mod mask_fixture_tests {
    #[test]
    fn wikipedia_icons_parse_approximately() {
        for svg in [include_str!("../../tests/fixtures/wiki-icon-search.svg"), include_str!("../../tests/fixtures/wiki-icon-menu.svg")] {
            let parsed = aurea::render::VectorImage::parse_approximate(svg);
            assert!(parsed.is_ok(), "{:?}", parsed.err());
        }
    }
}

#[cfg(test)]
mod mask_tests {
    use super::mask_markup;

    #[test]
    fn mask_markup_replaces_fills_with_current_colour() {
        let svg = r##"<svg xmlns="http://www.w3.org/2000/svg" width="20" viewBox="0 0 20 20" fill-rule="evenodd"><g fill="#000"><path d="M1 1h2v2H1z"/></g></svg>"##;
        let out = mask_markup(svg);
        assert!(out.starts_with(r##"<svg fill="currentColor" xmlns"##), "{out}");
        assert!(!out.contains("#000"), "{out}");
        assert!(out.contains(r##"fill-rule="evenodd""##), "{out}");
        assert!(aurea::render::VectorImage::parse_approximate(&out).is_ok());
    }

    #[test]
    fn style_gradient_fills_paint_black_like_attributes() {
        let svg = include_str!("../../tests/fixtures/wiki-compact.svg");
        assert!(aurea::render::VectorImage::parse_approximate(&super::svg_for_aurea(svg)).is_ok());
        let inline = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d="M0 0h10v10H0z" style="fill:url(#g);stroke:red"/></svg>"##;
        let out = super::svg_for_aurea(inline);
        assert!(out.contains(r##"style="fill:#000;stroke:red""##), "{out}");
        assert!(aurea::render::VectorImage::parse_approximate(&out).is_ok());
    }

    #[test]
    fn wikipedia_icons_decode_as_masks() {
        for svg in [include_str!("../../tests/fixtures/wiki-icon-search.svg"), include_str!("../../tests/fixtures/wiki-icon-menu.svg")] {
            assert!(super::PageImage::decode_mask(svg.as_bytes(), 1 << 20).is_some());
        }
    }
}

#[cfg(test)]
mod logo_svg_tests {
    use aurea::render::{CpuRasterizer, Color, Rect, Renderer};

    #[test]
    fn wikipedia_wordmark_draws_its_blue_mark() {
        let data = include_bytes!("../../tests/fixtures/wiki-wordmark.svg");
        let image = super::PageImage::decode(data, 1 << 20).expect("decodes");
        let super::PageImage::Vector(vector) = image else { panic!("not vector") };
        let mut raster = CpuRasterizer::with_size((200, 60));
        {
            let mut ctx = raster.begin_frame().unwrap();
            vector.draw(ctx.as_mut(), Rect::new(10.0, 10.0, 140.0, 22.0), Color::rgb(0, 0, 0), "Segoe UI").unwrap();
        }
        raster.end_frame().unwrap();
        let blue = raster.pixels().iter().filter(|p| **p == 0xff0e65c0).count();
        assert!(blue > 100, "blue pixels: {blue}");
    }

    #[test]
    fn tint_mask_keeps_the_alpha_and_takes_the_colour() {
        let image = aurea::render::Image::new((2, 1), vec![9, 9, 9, 255, 1, 2, 3, 0]);
        let tinted = super::tint_mask(&image, [10, 20, 30, 128]);
        assert_eq!(&tinted.data[..], &[10, 20, 30, 128, 10, 20, 30, 0]);
    }

    #[test]
    fn raster_mask_decodes_to_pixels() {
        let data = include_bytes!("../../tests/fixtures/mask-square.png");
        assert!(matches!(super::PageImage::decode_mask(data, 1 << 20), Some(super::PageImage::Raster(_))));
    }

    #[test]
    fn search_icon_data_url_decodes_as_mask() {
        let data = include_bytes!("../../tests/fixtures/wiki-search-icon.svg");
        assert!(super::PageImage::decode_mask(data, 1 << 20).is_some());
    }

    #[test]
    fn gradient_filled_icon_parses() {
        let data = include_bytes!("../../tests/fixtures/wiki-enwiki.svg");
        assert!(super::PageImage::decode(data, 1 << 20).is_some());
    }
}


#[cfg(test)]
mod image_format_tests {
    use super::PageImage;

    /// Decodes `data` as Rune's painter does, and returns its size and first pixel.
    fn decoded(data: &[u8]) -> Option<(u32, u32, [u8; 4])> {
        let image = aurea::window::clipboard::ClipboardImage::decode(data, 1 << 20).ok()?;
        Some((image.width, image.height, [image.rgba[0], image.rgba[1], image.rgba[2], image.rgba[3]]))
    }

    fn near(actual: [u8; 4], expected: [u8; 4]) -> bool {
        actual.iter().zip(expected).all(|(a, e)| (i32::from(*a) - i32::from(e)).abs() <= 8)
    }

    #[test]
    fn gif_paints_its_first_frame() {
        let data = include_bytes!("celeris/testdata/red.gif");
        let (w, h, px) = decoded(data).expect("gif decodes");
        assert_eq!((w, h), (8, 8));
        assert!(near(px, [255, 0, 0, 255]));
        assert!(matches!(PageImage::decode(data, 1 << 20), Some(PageImage::Raster(_))));
    }

    #[test]
    fn baseline_jpeg_decodes_to_its_colour() {
        let (w, h, px) = decoded(include_bytes!("celeris/testdata/base.jpg")).expect("jpeg decodes");
        assert_eq!((w, h), (8, 8));
        assert!(near(px, [255, 0, 0, 255]), "{px:?}");
    }

    #[test]
    fn progressive_jpeg_decodes_to_its_colour() {
        let (w, h, px) = decoded(include_bytes!("celeris/testdata/prog.jpg")).expect("progressive jpeg decodes");
        assert_eq!((w, h), (8, 8));
        assert!(near(px, [255, 0, 0, 255]), "{px:?}");
    }

    #[test]
    fn cmyk_jpeg_decodes_to_rgb() {
        // CMYK (0, 255, 255, 0) is red.
        let (w, h, px) = decoded(include_bytes!("celeris/testdata/cmyk.jpg")).expect("cmyk jpeg decodes");
        assert_eq!((w, h), (8, 8));
        assert!(near(px, [255, 0, 0, 255]), "{px:?}");
    }
}


#[cfg(test)]
mod webp_tests {
    use super::PageImage;

    #[test]
    fn lossless_webp_decodes_to_the_pixels_libwebp_gives() {
        let data = include_bytes!("celeris/testdata/webp_lossless_photo.webp");
        let image = aurea::window::clipboard::ClipboardImage::decode(data, 1 << 20).expect("webp decodes");
        assert_eq!((image.width, image.height), (61, 37));
        // The first pixel of libwebp's decode of this file is opaque black.
        assert_eq!(&image.rgba[..4], &[0, 0, 0, 255]);
        assert!(matches!(PageImage::decode(data, 1 << 20), Some(PageImage::Raster(_))));
    }
}
