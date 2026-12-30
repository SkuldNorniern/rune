//! A page owner that remains alive between navigation and resize commands.

use super::icon;
use super::{LOAD_STACK, LoadContext};
use crate::{
    browser::TabId,
    engine::{Composition, EngineEvent, KeyModifiers},
};
use crate::engine::inspect::{InspectAsk, InspectReply};
use celeris::{Browser, BrowserConfig};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

enum Command {
    Navigate {
        generation: u64,
        url: String,
        post: Option<celeris::FormPost>,
        interrupt: Arc<AtomicBool>,
    },
    Resize((u32, u32)),
    /// Lay the current document out again, for a tab coming back on screen.
    Redraw,
    /// The page's zoom factor changed.
    Zoom(f32),
    /// The page prefers a dark colour scheme (or not).
    PrefersDark(bool),
    /// Choose option `index` of the open `<select>` popup.
    SelectChoose(usize),
    /// A question or change of the developer tools.
    Inspect(InspectAsk),
    /// A button went down over the current document (0 primary, 1 middle, 2 secondary).
    PointerDown {
        x: f32,
        y: f32,
        button: u8,
        clicks: u32,
    },
    /// A button came up over the current document; the click fires here.
    PointerUp {
        x: f32,
        y: f32,
        button: u8,
    },
    /// The secondary button was clicked: ask the page about its context menu.
    ContextMenu {
        x: f32,
        y: f32,
    },
    /// The pointer moved over the document, at (x, y) in page content coordinates.
    PointerMove {
        x: f32,
        y: f32,
    },
    /// The modifier keys held for the pointer events that follow.
    Modifiers(crate::engine::KeyModifiers),
    /// A wheel turn of `dy` pixels over the document at (x, y).
    Wheel {
        x: f32,
        y: f32,
        dy: f32,
    },
    /// Keyboard scrolling of the document by `dy` pixels.
    Scroll {
        dy: f32,
    },
    /// A key pressed or released on the document.
    Key {
        key: String,
        code: String,
        modifiers: KeyModifiers,
        pressed: bool,
    },
    /// Committed text that did not come from a key press.
    Text(String),
    /// A step of an IME composition in the focused field.
    Composition(Composition),
    Control {
        node: usize,
        action: crate::engine::ControlAction,
    },
    Stop,
    Close,
}

pub(super) struct View {
    tx: UnboundedSender<Command>,
    interrupt: Option<Arc<AtomicBool>>,
}

impl View {
    pub(super) fn spawn(
        context: LoadContext,
        tab: TabId,
        viewport: (u32, u32),
    ) -> std::io::Result<Self> {
        let (tx, rx) = unbounded_channel();
        std::thread::Builder::new()
            .name(format!("celeris-page-{}", tab.get()))
            .stack_size(LOAD_STACK)
            .spawn(move || {
                let _live = Live::count(&context.live);
                context.runtime.block_on(run(&context, tab, viewport, rx));
            })?;
        Ok(Self {
            tx,
            interrupt: None,
        })
    }

    pub(super) fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    pub(super) fn navigate(&mut self, generation: u64, url: String, post: Option<crate::engine::FormPost>) -> std::io::Result<()> {
        self.interrupt();
        let interrupt = Arc::new(AtomicBool::new(false));
        self.interrupt = Some(interrupt.clone());
        self.tx
            .send(Command::Navigate {
                generation,
                url,
                post: post.map(|p| celeris::FormPost { content_type: p.content_type, body: p.body, origin: p.origin, referrer: p.referrer }),
                interrupt,
            })
            .map_err(|_| std::io::Error::other("Page worker disconnected. / 페이지 작업자 연결이 끊어졌습니다."))
    }

    pub(super) fn resize(&self, viewport: (u32, u32)) {
        let _ = self.tx.send(Command::Resize(viewport));
    }
    pub(super) fn redraw(&self) {
        let _ = self.tx.send(Command::Redraw);
    }

    pub(super) fn control(&self, node: usize, action: crate::engine::ControlAction) {
        let _ = self.tx.send(Command::Control { node, action });
    }
    pub(super) fn inspect(&self, ask: InspectAsk) {
        let _ = self.tx.send(Command::Inspect(ask));
    }
    pub(super) fn select_choose(&self, index: usize) {
        let _ = self.tx.send(Command::SelectChoose(index));
    }
    pub(super) fn zoom(&self, factor: f32) {
        let _ = self.tx.send(Command::Zoom(factor));
    }
    pub(super) fn prefers_dark(&self, dark: bool) {
        let _ = self.tx.send(Command::PrefersDark(dark));
    }
    pub(super) fn pointer_down(&self, x: f32, y: f32, button: u8, clicks: u32) {
        let _ = self.tx.send(Command::PointerDown { x, y, button, clicks });
    }
    pub(super) fn pointer_up(&self, x: f32, y: f32, button: u8) {
        let _ = self.tx.send(Command::PointerUp { x, y, button });
    }
    pub(super) fn context_menu(&self, x: f32, y: f32) {
        let _ = self.tx.send(Command::ContextMenu { x, y });
    }
    pub(super) fn pointer_move(&self, x: f32, y: f32) {
        let _ = self.tx.send(Command::PointerMove { x, y });
    }
    pub(super) fn modifiers(&self, modifiers: crate::engine::KeyModifiers) {
        let _ = self.tx.send(Command::Modifiers(modifiers));
    }
    pub(super) fn wheel(&self, x: f32, y: f32, dy: f32) {
        let _ = self.tx.send(Command::Wheel { x, y, dy });
    }
    pub(super) fn scroll(&self, dy: f32) {
        let _ = self.tx.send(Command::Scroll { dy });
    }
    pub(super) fn key(&self, key: String, code: String, modifiers: KeyModifiers, pressed: bool) {
        let _ = self.tx.send(Command::Key { key, code, modifiers, pressed });
    }
    pub(super) fn text(&self, text: String) {
        let _ = self.tx.send(Command::Text(text));
    }
    pub(super) fn composition(&self, composition: Composition) {
        let _ = self.tx.send(Command::Composition(composition));
    }
    pub(super) fn stop(&self) {
        self.interrupt();
        let _ = self.tx.send(Command::Stop);
    }
    fn interrupt(&self) {
        if let Some(flag) = &self.interrupt {
            flag.store(true, Ordering::Relaxed);
        }
    }
}

impl Drop for View {
    fn drop(&mut self) {
        self.interrupt();
        let _ = self.tx.send(Command::Close);
    }
}

/// Counts a running page thread until dropped.
struct Live(Arc<std::sync::atomic::AtomicUsize>);

impl Live {
    fn count(live: &Arc<std::sync::atomic::AtomicUsize>) -> Self {
        live.fetch_add(1, Ordering::SeqCst);
        Self(Arc::clone(live))
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

struct Document {
    browser: Browser,
    /// The rest of the page's load, while its scripts and frames still arrive.
    loading: Option<celeris::Loading>,
    output: std::sync::mpsc::Receiver<(String, String)>,
    /// Set to stop the page's running script.
    interrupt: Arc<AtomicBool>,
    /// When the page was last painted.
    painted: std::time::Instant,
    generation: u64,
    /// The element the pointer was last reported over, to repaint only on a change.
    hovered: Option<usize>,
    /// The page's timers changed it and the frame is not yet repainted.
    repaint_due: bool,
    /// Timer-driven repaints wait until this, so input never queues behind a run of them.
    repaint_after: std::time::Instant,
    /// The layout and the requests the developer tools last heard of, and when.
    inspected: (Option<u64>, u64, std::time::Instant),
}

enum LoadResult {
    Begun(Result<celeris::Loading, String>),
    Replaced(Command),
    Stopped,
    Closed,
}

fn wanted(context: &LoadContext, tab: TabId, generation: u64) -> bool {
    context.surfaces.lock().wanted.get(&tab) == Some(&generation)
}

/// Longest wait for a page's icon. The icon loads on its own task, so the page never waits for it.
const ICON_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(8);

/// Hands the page's clipboard requests (from its keys and its copy buttons) to the window.
fn clipboard_requests(context: &LoadContext, tab: TabId, browser: &mut Browser) {
    match browser.take_clipboard_request() {
        Some(celeris::ClipboardRequest::Copy(text) | celeris::ClipboardRequest::Cut(text)) => {
            context.sink.send(EngineEvent::PageCopied { tab, text });
        }
        Some(celeris::ClipboardRequest::Paste) => {
            context.sink.send(EngineEvent::PasteRequested { tab });
        }
        None => {}
    }
}

/// Hands the page's navigation and history requests to the window, then
/// fetches its icon and hands that over too.
fn page_requests(context: &LoadContext, tab: TabId, generation: u64, browser: &mut Browser) {
    clipboard_requests(context, tab, browser);
    let mut icons = Vec::new();
    for request in browser.take_page_requests() {
        let event = match request {
            celeris::PageRequest::Navigate { url, replace } => EngineEvent::PageNavigation { tab, generation, url, replace },
            celeris::PageRequest::Submit { url, post, new_tab } => {
                let post = crate::engine::FormPost { content_type: post.content_type, body: post.body, origin: post.origin, referrer: post.referrer };
                EngineEvent::FormSubmitted { tab, generation, url, post, new_tab }
            }
            celeris::PageRequest::UrlChanged { url, replace } => EngineEvent::PageUrlChanged { tab, generation, url, replace },
            celeris::PageRequest::Traverse { delta } => EngineEvent::HistoryStep { tab, generation, delta },
            celeris::PageRequest::OpenTab { url, background } => EngineEvent::OpenTabRequested { tab, url, background },
            celeris::PageRequest::Favicon { url } => {
                icons.push(url);
                continue;
            }
            celeris::PageRequest::SelectPopup { options, selected, rect } => EngineEvent::SelectPopup {
                tab,
                generation,
                options: options
                    .into_iter()
                    .map(|o| crate::engine::SelectOption { label: o.label, disabled: o.disabled, group: o.group })
                    .collect(),
                selected,
                rect,
            },
        };
        context.sink.send(event);
    }
    for url in icons {
        // The icon loads on its own task, so the page's commands never wait for it.
        let fetcher = browser.fetcher();
        let sink = context.sink.clone();
        let surfaces = context.surfaces.clone();
        context.runtime.spawn(async move {
            let bytes = match tokio::time::timeout(ICON_TIMEOUT, fetcher.fetch_bytes(&url)).await {
                Ok(Ok((bytes, _))) => bytes,
                _ => return,
            };
            // Decoding and shrinking take real time; keep them off the runtime's workers.
            let Ok(Some(icon)) = tokio::task::spawn_blocking(move || icon::decode(&bytes)).await else { return };
            if surfaces.lock().committed.get(&tab) != Some(&generation) {
                return;
            }
            sink.send(EngineEvent::FaviconChanged { tab, generation, icon });
        });
    }
}

fn console(
    context: &LoadContext,
    tab: TabId,
    generation: u64,
    rx: &std::sync::mpsc::Receiver<(String, String)>,
) {
    for (level, message) in rx.try_iter() {
        if wanted(context, tab, generation) {
            context.sink.send(EngineEvent::Console {
                tab,
                level,
                message,
            });
        }
    }
}

/// How often the developer tools hear that the page changed.
const INSPECT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// Tells the developer tools, when they look at the page, that it changed.
fn tell_changes(context: &LoadContext, tab: TabId, document: &mut Document) {
    if document.inspected.2.elapsed() < INSPECT_INTERVAL || !context.surfaces.inspected(tab) {
        return;
    }
    let layout = document.browser.page_revision().or(document.inspected.0);
    let requests = document.browser.requests_revision();
    let (page, network) = (layout != document.inspected.0, requests != document.inspected.1);
    document.inspected = (layout, requests, std::time::Instant::now());
    if page || network {
        context.sink.send(EngineEvent::Inspected { tab, reply: InspectReply::Changed { page, network } });
    }
}

/// Answers the developer tools. Returns whether the page may have changed.
fn inspect(context: &LoadContext, tab: TabId, document: &mut Document, ask: InspectAsk) -> bool {
    let browser = &mut document.browser;
    let reply = match ask {
        InspectAsk::Open(open) => {
            browser.set_inspected(open);
            return false;
        }
        InspectAsk::Run { source, node } => {
            browser.run_in_console(&source, node);
            return true;
        }
        InspectAsk::Edit { node, edit } => {
            browser.inspect_edit(node, &edit);
            return true;
        }
        InspectAsk::RemoveItem { key, session } => {
            let area = if session { "sessionStorage" } else { "localStorage" };
            let _ = browser.evaluate_script(&format!("{area}.removeItem({});", script_string(&key)), "developer tools");
            return false;
        }
        InspectAsk::RemoveCookie(cookie) => {
            browser.remove_cookie(&cookie);
            return false;
        }
        InspectAsk::ClearRequests => {
            browser.clear_requests();
            InspectReply::Requests(Vec::new())
        }
        InspectAsk::Tree(open) => InspectReply::Tree(browser.inspect_tree(&open)),
        InspectAsk::Find(text) => InspectReply::Found(browser.inspect_find(&text)),
        InspectAsk::Node(node) => InspectReply::Node(browser.inspect_node(node).map(Box::new)),
        InspectAsk::Requests => InspectReply::Requests(browser.requests()),
        InspectAsk::Reply(id) => InspectReply::Reply { id, text: browser.request_reply(id) },
        InspectAsk::Storage => InspectReply::Storage(browser.inspect_storage()),
        InspectAsk::Speed => InspectReply::Speed(browser.inspect_speed()),
    };
    context.sink.send(EngineEvent::Inspected { tab, reply });
    false
}

/// `text` as a script's string.
fn script_string(text: &str) -> String {
    let units: String = text.encode_utf16().map(|unit| format!("\\u{unit:04x}")).collect();
    format!("\"{units}\"")
}

/// How often a live page gets its due timers and messages run.
const PUMP_INTERVAL: std::time::Duration = std::time::Duration::from_millis(16);

/// Runs the live page's due work and repaints when it ran anything.
fn pump(context: &LoadContext, tab: TabId, page: &mut Option<Document>, viewport: (u32, u32)) {
    let ran = match page.as_mut() {
        Some(document) => document.browser.pump(),
        None => false,
    };
    let Some(document) = page.as_mut() else { return };
    console(context, tab, document.generation, &document.output);
    tell_changes(context, tab, document);
    if document.browser.take_memory_stop() {
        context.sink.send(EngineEvent::MemoryStopped { tab, generation: document.generation });
    }
    document.repaint_due |= ran;
    // A repaint costs about as long as the last one; waiting twice that between them keeps input free.
    if !document.repaint_due || std::time::Instant::now() < document.repaint_after {
        return;
    }
    let started = std::time::Instant::now();
    reflow(context, tab, page, viewport);
    let cost = started.elapsed();
    if let Some(document) = page.as_mut() {
        let rest = if document.loading.is_some() { 4 } else { 2 };
        document.repaint_after = std::time::Instant::now() + cost * rest;
    }
}

/// The next command. While a page is live, its timers keep running in the
/// meantime; with no page there is nothing to run and the wait is plain.
async fn next_command(
    context: &LoadContext,
    tab: TabId,
    rx: &mut UnboundedReceiver<Command>,
    tick: &mut tokio::time::Interval,
    page: &mut Option<Document>,
    viewport: (u32, u32),
) -> Option<Command> {
    loop {
        if page.is_none() {
            return rx.recv().await;
        }
        // Input first: a command that waits goes before the page's timers and its load, which take turns.
        if let Ok(command) = rx.try_recv() {
            return Some(command);
        }
        tokio::select! {
            command = rx.recv() => return command,
            _ = tick.tick() => pump(context, tab, page, viewport),
            () = more_loaded(page) => load_step(context, tab, page, viewport).await,
        }
    }
}

/// Waits until the next part of the page's load is here; forever when nothing is left to load.
async fn more_loaded(page: &mut Option<Document>) {
    match page.as_mut().and_then(|document| document.loading.as_mut()) {
        Some(loading) => loading.ready().await,
        None => std::future::pending().await,
    }
}

/// Runs the part of the page's load that has come.
async fn load_step(context: &LoadContext, tab: TabId, page: &mut Option<Document>, viewport: (u32, u32)) {
    let Some(document) = page.as_mut() else { return };
    let Some(loading) = document.loading.as_mut() else { return };
    let changed = document.browser.load_step(loading).await;
    document.repaint_due |= changed.unwrap_or(true);
    let generation = document.generation;
    page_requests(context, tab, generation, &mut document.browser);
    // What a script said comes before the news that the page is done.
    console(context, tab, generation, &document.output);
    if changed.is_none() {
        document.loading = None;
        // The page is painted as it is in the end before it counts as done.
        reflow(context, tab, page, viewport);
        context.sink.send(EngineEvent::NavigationFinished { tab, generation });
    }
}

/// Publishes the page's frame. The engine reuses its last layout unless the page changed.
fn reflow(context: &LoadContext, tab: TabId, page: &mut Option<Document>, viewport: (u32, u32)) {
    let Some(page) = page else { return };
    page.repaint_due = false;
    page.painted = std::time::Instant::now();
    page.browser.set_viewport_size(viewport.0, viewport.1);
    let Some(frame) = page.browser.reflow() else {
        return;
    };
    let decoded = context.surfaces.lock().images.get(&tab).cloned().unwrap_or_default();
    let fresh = decode_images(&frame, &decoded);
    let mut state = context.surfaces.lock();
    if state.committed.get(&tab) != Some(&page.generation) {
        return;
    }
    if !fresh.is_empty() {
        // Decoded pictures are shared, so growing the map copies only pointers.
        let mut images = (*decoded).clone();
        images.extend(fresh);
        state.images.insert(tab, Arc::new(images));
    }
    let shown = state.publish(tab, frame, page.browser.scroll_offset().1, page.browser.caret_rect(), page.browser.page_colour());
    drop(state);
    if shown {
        context.sink.send(EngineEvent::FrameReady { tab });
    }
}

/// The longest the page goes unpainted while input keeps coming.
const INPUT_PAINT: std::time::Duration = std::time::Duration::from_millis(100);

/// Repaints after input, once for all the input that is waiting.
fn repaint(context: &LoadContext, tab: TabId, page: &mut Option<Document>, viewport: (u32, u32), rx: &UnboundedReceiver<Command>) {
    if let Some(document) = page.as_mut()
        && !rx.is_empty()
        && document.painted.elapsed() < INPUT_PAINT
    {
        document.repaint_due = true;
        document.repaint_after = std::time::Instant::now();
        return;
    }
    reflow(context, tab, page, viewport);
}

struct PageLoad<'a> {
    context: &'a LoadContext,
    tab: TabId,
    generation: u64,
    url: &'a str,
    post: Option<&'a celeris::FormPost>,
    output: &'a std::sync::mpsc::Receiver<(String, String)>,
}

async fn load(
    browser: &mut Browser,
    scope: PageLoad<'_>,
    viewport: &mut (u32, u32),
    rx: &mut UnboundedReceiver<Command>,
    page: &mut Option<Document>,
) -> LoadResult {
    let PageLoad {
        context,
        tab,
        generation,
        url,
        post,
        output,
    } = scope;
    let mut pending = None;
    let future = browser.begin_from(url, post);
    tokio::pin!(future);
    let mut tick = tokio::time::interval(std::time::Duration::from_millis(20));
    loop {
        tokio::select! {
            result = &mut future => return LoadResult::Begun(result.map_err(|error| error.to_string())),
            command = async { match pending.take() { Some(command) => Some(command), None => rx.recv().await } } => match command {
                Some(Command::Resize(size)) => { *viewport = size; reflow(context, tab, page, size); },
                Some(Command::Redraw) => reflow(context, tab, page, *viewport),
                Some(command @ Command::Navigate { .. }) => return LoadResult::Replaced(command),
                Some(Command::Stop) => return LoadResult::Stopped,
                Some(Command::Close) | None => return LoadResult::Closed,
                // The page on screen stays usable until the next one takes its place.
                Some(command) => pending = input(context, tab, command, page, *viewport, rx),
            },
            _ = tick.tick() => console(context, tab, generation, output),
        }
    }
}

fn page_modifiers(modifiers: crate::engine::KeyModifiers) -> celeris::Modifiers {
    celeris::Modifiers { alt: modifiers.alt, ctrl: modifiers.ctrl, meta: modifiers.meta, shift: modifiers.shift }
}

/// Gives the page one command of the user's: pointer, keys, text, zoom and the like. Returns the
/// command read behind it that is still to do.
fn input(
    context: &LoadContext,
    tab: TabId,
    command: Command,
    page: &mut Option<Document>,
    viewport: (u32, u32),
    rx: &mut UnboundedReceiver<Command>,
) -> Option<Command> {
    let mut pending = None;
    match command {
        Command::Control { node, action } => {
            if let Some(document) = page.as_mut() {
                let browser = &mut document.browser;
                match action {
                    crate::engine::ControlAction::Activate => browser.activate(node),
                    crate::engine::ControlAction::SetValue(value) => browser.set_control_value(node, &value),
                    crate::engine::ControlAction::Submit => browser.submit(node),
                };
                let generation = document.generation;
                page_requests(context, tab, generation, &mut document.browser);
            }
            reflow(context, tab, page, viewport);
        }
        Command::PointerDown { x, y, button, clicks } => {
            if let Some(document) = page.as_mut() {
                let outcome = document.browser.pointer_down_clicks(x, y, button, clicks);
                if button == 1 {
                    context.sink.send(EngineEvent::MiddlePressed { tab, x, y, prevented: outcome.prevented });
                }
            }
            // A press can change :active and :focus styles.
            repaint(context, tab, page, viewport, rx);
        }
        Command::PointerUp { x, y, button } => {
            if let Some(document) = page.as_mut() {
                document.browser.pointer_up_button(x, y, button);
                let generation = document.generation;
                page_requests(context, tab, generation, &mut document.browser);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::ContextMenu { x, y } => {
            if let Some(document) = page.as_mut() {
                let outcome = document.browser.context_menu(x, y);
                let field = document.browser.text_field_focused();
                let selection = if field { String::new() } else { document.browser.selected_text() };
                context.sink.send(EngineEvent::ContextMenu { tab, prevented: outcome.prevented, link: outcome.link, selection, field });
            }
        }
        Command::Modifiers(modifiers) => {
            if let Some(document) = page.as_mut() {
                document.browser.set_pointer_modifiers(page_modifiers(modifiers));
            }
        }
        Command::PointerMove { mut x, mut y } => {
            // Only the latest of the moves waiting in a row matters.
            while let Ok(command) = rx.try_recv() {
                if let Command::PointerMove { x: next_x, y: next_y } = command {
                    (x, y) = (next_x, next_y);
                } else {
                    pending = Some(command);
                    break;
                }
            }
            let Some(document) = page.as_mut() else { return pending };
            // The element under the pointer comes from the frame on screen.
            let under = context.surfaces.frame(tab).and_then(|frame| frame.node_at((x, y)));
            document.browser.pointer_move(x, y);
            let cursor = document.browser.cursor_at(x, y);
            context.surfaces.lock().cursors.insert(tab, cursor);
            let generation = document.generation;
            page_requests(context, tab, generation, &mut document.browser);
            // A change of element can change `:hover`, a drag the selection, and the page's own
            // listeners anything; other moves repaint nothing.
            if under != document.hovered || document.browser.is_dragging() || document.browser.needs_paint() {
                document.hovered = under;
                repaint(context, tab, page, viewport, rx);
            }
        }
        Command::Wheel { mut x, mut y, mut dy } => {
            // Turns waiting in a row the same way scroll once, by their sum.
            while let Ok(command) = rx.try_recv() {
                match command {
                    Command::Wheel { x: next_x, y: next_y, dy: more } if (more < 0.0) == (dy < 0.0) => {
                        (x, y, dy) = (next_x, next_y, dy + more);
                    }
                    command => {
                        pending = Some(command);
                        break;
                    }
                }
            }
            if let Some(document) = page.as_mut() {
                let scrolled = document.browser.wheel(x, y, 0.0, dy).scrolled;
                let generation = document.generation;
                page_requests(context, tab, generation, &mut document.browser);
                if scrolled || document.browser.needs_paint() {
                    repaint(context, tab, page, viewport, rx);
                }
            }
        }
        Command::Inspect(ask) => {
            if let Some(document) = page.as_mut()
                && inspect(context, tab, document, ask)
            {
                let generation = document.generation;
                page_requests(context, tab, generation, &mut document.browser);
                console(context, tab, generation, &document.output);
                repaint(context, tab, page, viewport, rx);
            }
        }
        Command::SelectChoose(index) => {
            if let Some(document) = page.as_mut() {
                document.browser.select_choose(index);
                // The change handler may navigate; the page's requests go out now.
                let generation = document.generation;
                page_requests(context, tab, generation, &mut document.browser);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::PrefersDark(dark) => {
            if let Some(document) = page.as_mut() {
                document.browser.set_prefers_dark(dark);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::Zoom(factor) => {
            if let Some(document) = page.as_mut() {
                document.browser.set_zoom(factor);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::Scroll { dy } => {
            if let Some(document) = page.as_mut() {
                let (x, y) = document.browser.scroll_offset();
                document.browser.scroll_to(x, y + dy);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::Key { key, code, modifiers, pressed } => {
            if let Some(document) = page.as_mut() {
                let modifiers = page_modifiers(modifiers);
                let prevented = if pressed {
                    document.browser.key_down(&key, &code, modifiers).prevented
                } else {
                    document.browser.key_up(&key, &code, modifiers).prevented
                };
                // Keys the page did not use scroll it, as the window's arrow keys do.
                if pressed && !prevented && !document.browser.text_field_focused() {
                    let height = viewport.1 as f32;
                    key_scroll(&mut document.browser, &key, modifiers.shift, height);
                }
                let generation = document.generation;
                page_requests(context, tab, generation, &mut document.browser);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::Text(text) => {
            if let Some(document) = page.as_mut() {
                document.browser.text_input(&text);
            }
            repaint(context, tab, page, viewport, rx);
        }
        Command::Composition(composition) => {
            if let Some(document) = page.as_mut() {
                match composition {
                    Composition::Start => document.browser.ime_start(),
                    Composition::Update(text) => document.browser.ime_update(&text),
                    Composition::End(text) => document.browser.ime_end(&text),
                }
            }
            repaint(context, tab, page, viewport, rx);
        }
        command @ (Command::Close | Command::Stop | Command::Redraw | Command::Resize(_) | Command::Navigate { .. }) => return Some(command),
    }
    pending
}

async fn run(
    context: &LoadContext,
    tab: TabId,
    mut viewport: (u32, u32),
    mut rx: UnboundedReceiver<Command>,
) {
    let mut page = None;
    let mut pending = None;
    let mut tick = tokio::time::interval(PUMP_INTERVAL);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        let command = match pending.take() {
            Some(command) => command,
            None => match next_command(context, tab, &mut rx, &mut tick, &mut page, viewport).await {
                Some(command) => command,
                None => break,
            },
        };
        match command {
            Command::Close => break,
            Command::Stop => {
                // What has not come yet stays out; the page keeps what it has.
                if let Some(document) = page.as_mut()
                    && document.loading.take().is_some()
                {
                    let generation = document.generation;
                    context.sink.send(EngineEvent::NavigationFinished { tab, generation });
                }
                // Only what ran was stopped: the page's later scripts run.
                if let Some(document) = page.as_ref() {
                    document.interrupt.store(false, Ordering::Relaxed);
                }
                reflow(context, tab, &mut page, viewport);
            }
            Command::Redraw => reflow(context, tab, &mut page, viewport),
            Command::Resize(size) => {
                viewport = size;
                // Collapse consecutive resize messages, preserving command order.
                while let Ok(command) = rx.try_recv() {
                    if let Command::Resize(size) = command {
                        viewport = size;
                    } else {
                        pending = Some(command);
                        break;
                    }
                }
                reflow(context, tab, &mut page, viewport);
            }
            command @ (Command::Control { .. }
            | Command::PointerDown { .. }
            | Command::PointerUp { .. }
            | Command::ContextMenu { .. }
            | Command::PointerMove { .. }
            | Command::Modifiers(_)
            | Command::Wheel { .. }
            | Command::Scroll { .. }
            | Command::Zoom(_)
            | Command::PrefersDark(_)
            | Command::SelectChoose(_)
            | Command::Inspect(_)
            | Command::Key { .. }
            | Command::Text(_)
            | Command::Composition(_)) => {
                pending = input(context, tab, command, &mut page, viewport, &mut rx);
                if let Some(document) = page.as_mut() {
                    document.browser.follow_frame_links().await;
                    if document.browser.needs_paint() {
                        repaint(context, tab, &mut page, viewport, &mut rx);
                    }
                }
            }
            Command::Navigate {
                generation,
                url,
                post,
                interrupt,
            } => {
                if interrupt.load(Ordering::Relaxed) || !wanted(context, tab, generation) {
                    continue;
                }
                if !context
                    .sink
                    .send(EngineEvent::NavigationStarted { tab, generation })
                {
                    break;
                }
                // Only what ran was stopped: the page on screen works until the next one is here, and
                // stays when the address turns out to be no page.
                if let Some(document) = page.as_ref() {
                    document.interrupt.store(false, Ordering::Relaxed);
                }
                let config = BrowserConfig {
                    headless: false,
                    debug: false,
                    enable_javascript: true,
                };
                let mut browser = match Browser::with_network(config, context.network.clone()) {
                    Ok(mut browser) => {
                        browser.set_language(super::page_language());
                        if page.as_ref().is_some_and(|before| before.browser.user_acted_near(&url)) {
                            browser.set_user_active();
                        }
                        browser.set_media_backend(Arc::new(super::media::Backend(context.surfaces.media())));
                        browser.set_canvas_backend(Arc::new(super::canvas::Backend(crate::ui::page_font_family())));
                        browser
                    }
                    Err(error) => {
                        context.sink.send(EngineEvent::LoadFailed {
                            tab,
                            generation,
                            message: error.to_string(),
                        });
                        continue;
                    }
                };
                browser.set_zoom(context.surfaces.zoom(tab));
                let initial_dark = context.surfaces.prefers_dark();
                browser.set_prefers_dark(initial_dark);
                browser.set_viewport_size(viewport.0, viewport.1);
                browser.set_text_measure(context.measure.clone());
                browser.set_interrupt_flag(Some(interrupt.clone()));
                let (tx, output) = std::sync::mpsc::channel();
                browser.set_console_log_sender(tx);
                browser.set_inspected(context.surfaces.inspected(tab));
                let outcome = load(
                    &mut browser,
                    PageLoad {
                        context,
                        tab,
                        generation,
                        url: &url,
                        post: post.as_ref(),
                        output: &output,
                    },
                    &mut viewport,
                    &mut rx,
                    &mut page,
                )
                .await;
                console(context, tab, generation, &output);
                match outcome {
                    LoadResult::Closed => break,
                    LoadResult::Stopped => reflow(context, tab, &mut page, viewport),
                    LoadResult::Replaced(command) => pending = Some(command),
                    LoadResult::Begun(Err(message)) => {
                        if wanted(context, tab, generation) && !interrupt.load(Ordering::Relaxed) {
                            context.sink.send(EngineEvent::LoadFailed {
                                tab,
                                generation,
                                message,
                            });
                        }
                    }
                    LoadResult::Begun(Ok(loading)) => {
                        if interrupt.load(Ordering::Relaxed) {
                            continue;
                        }
                        browser.set_viewport_size(viewport.0, viewport.1);
                        browser.set_zoom(context.surfaces.zoom(tab));
                        // A colour scheme change while the page loaded applies to the loaded page.
                        let dark = context.surfaces.prefers_dark();
                        if dark != initial_dark {
                            browser.set_prefers_dark(dark);
                        }
                        let Some(frame) = browser.reflow() else { continue };
                        let url = loading.url().to_string();
                        let images = decode_images(&frame, &super::PageImages::new());
                        let mut state = context.surfaces.lock();
                        if state.wanted.get(&tab) != Some(&generation) {
                            continue;
                        }
                        state.publish(tab, frame, browser.scroll_offset().1, browser.caret_rect(), browser.page_colour());
                        state.committed.insert(tab, generation);
                        state.images.insert(tab, Arc::new(images));
                        drop(state);
                        let title = browser.title().map(str::to_string);
                        page = Some(Document {
                            browser,
                            loading: Some(loading),
                            output,
                            interrupt: interrupt.clone(),
                            painted: std::time::Instant::now(),
                            generation,
                            hovered: None,
                            repaint_due: false,
                            repaint_after: std::time::Instant::now(),
                            inspected: (None, 0, std::time::Instant::now()),
                        });
                        context.sink.send(EngineEvent::NavigationCommitted {
                            tab,
                            generation,
                            url,
                        });
                        if let Some(title) = title {
                            context.sink.send(EngineEvent::TitleChanged {
                                tab,
                                generation,
                                title,
                            });
                        }
                        context.sink.send(EngineEvent::FrameReady { tab });
                        // After the commit, so an address the page set wins.
                        if let Some(document) = page.as_mut() {
                            page_requests(context, tab, generation, &mut document.browser);
                        }
                    }
                }
            }
        }
    }
}

/// Pixels an arrow key scrolls the page by.
const KEY_SCROLL_STEP: f32 = 48.0;

/// Scrolls the document for a navigation key the page did not use.
fn key_scroll(browser: &mut Browser, key: &str, shift: bool, page_height: f32) {
    let (x, y) = browser.scroll_offset();
    let dy = match key {
        "ArrowUp" => -KEY_SCROLL_STEP,
        "ArrowDown" => KEY_SCROLL_STEP,
        // Space pages down; Shift+Space pages up.
        " " if shift => -page_height * 0.9,
        " " => page_height * 0.9,
        "PageUp" => -page_height * 0.9,
        "PageDown" => page_height * 0.9,
        "Home" => f32::MIN,
        "End" => f32::MAX,
        _ => return,
    };
    browser.scroll_to(x, y + dy);
}

/// Largest image file decoded.
pub(super) const MAX_IMAGE_BYTES: usize = 64 * 1024 * 1024;

/// The frame's images that are not in `known`, decoded on the engine's worker threads.
pub(crate) fn decode_images(frame: &celeris::rendering::DisplayList, known: &super::PageImages) -> super::PageImages {
    let mut seen = std::collections::HashSet::new();
    // Images and masks share the map; a mask's key is kept apart from its URL.
    let pending: Vec<(String, &[u8], bool)> = frame
        .items()
        .iter()
        .filter_map(|item| match item {
            celeris::rendering::DisplayItem::Image { url, data: Some(data), .. } => Some((url.clone(), &data[..], false)),
            celeris::rendering::DisplayItem::Background { fill: celeris::rendering::BackgroundFill::Image { url, data: Some(data), .. }, .. } => Some((url.clone(), &data[..], false)),
            celeris::rendering::DisplayItem::Mask { url, data: Some(data), .. } => Some((super::mask_key(url), &data[..], true)),
            _ => None,
        })
        .filter(|(key, _, _)| !known.contains_key(key) && seen.insert(key.clone()))
        .collect();
    let decoded = celeris::parallel::map(&pending, |(_, data, mask)| {
        if *mask { super::PageImage::decode_mask(data, MAX_IMAGE_BYTES) } else { super::PageImage::decode(data, MAX_IMAGE_BYTES) }
    });
    pending
        .into_iter()
        .zip(decoded)
        .map(|((key, _, _), image)| (key, Arc::new(image.unwrap_or(super::PageImage::Broken))))
        .collect()
}

#[cfg(test)]
mod tests;
