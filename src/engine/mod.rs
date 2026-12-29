//! The boundary between Rune and a web engine.
//!
//! Rune sends [`EngineCommand`]s; the engine answers with [`EngineEvent`]s
//! through an [`EventSink`]. Navigation events carry the generation of the
//! navigation they belong to so the controller can drop stale ones.

#[cfg(feature = "celeris")]
pub mod celeris;
pub mod fake;
pub mod inspect;

use std::collections::VecDeque;
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use crate::browser::TabId;

/// What an engine can do. Check these instead of assuming.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineCapabilities {
    pub find_in_page: bool,
    pub devtools: bool,
    pub downloads: bool,
    pub permissions: bool,
    pub suspension: bool,
    pub javascript: bool,
}

/// A form on its way to a site. Logs show its size only: forms carry passwords.
#[derive(Clone, PartialEq)]
pub struct FormPost {
    pub content_type: String,
    pub body: Vec<u8>,
    pub origin: String,
    pub referrer: Option<String>,
}

impl std::fmt::Debug for FormPost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormPost").field("bytes", &self.body.len()).finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineCommand {
    /// A view browsing as `profile`; `None` is private: nothing kept.
    CreateView {
        tab: TabId,
        profile: Option<crate::browser::ProfileId>,
    },
    Navigate {
        tab: TabId,
        generation: u64,
        url: String,
        /// The form to send there; a plain load without one.
        post: Option<FormPost>,
    },
    /// Drops the engine's stored copy of `url` for this tab's profile, so the next load fetches it again.
    ForgetCached {
        tab: TabId,
        url: String,
    },
    /// Abandon the running load. Later events for this tab, such as
    /// navigations the page starts itself, belong to `generation`.
    Stop {
        tab: TabId,
        generation: u64,
    },
    /// Where the page area is, in logical pixels relative to the window.
    Resize {
        tab: TabId,
        x: i32,
        y: i32,
        width: u32,
        height: u32,
    },
    SetVisible {
        tab: TabId,
        visible: bool,
    },
    CloseView {
        tab: TabId,
    },
    /// Give keyboard focus back to the window, for typing in browser chrome.
    ReleaseFocus {
        tab: TabId,
    },
    /// A question or change of the developer tools; the answer comes as `Inspected`.
    Inspect {
        tab: TabId,
        ask: inspect::InspectAsk,
    },
    /// Open the engine's own developer tools, where it has them.
    OpenDevTools {
        tab: TabId,
    },
    /// The user used one of the page's form controls, which the engine
    /// named by `node` in the frame it drew.
    PageControl {
        tab: TabId,
        node: usize,
        action: ControlAction,
    },
    /// A button went down on the page at (x, y) in page content coordinates
    /// (0 primary, 1 middle, 2 secondary). The engine runs the page's pointerdown
    /// and mousedown listeners.
    PagePointerDown {
        tab: TabId,
        x: f32,
        y: f32,
        button: u8,
        /// Clicks in a row, the last one included: 2 for a double click.
        clicks: u32,
    },
    /// A button came up over the page at (x, y). The engine fires the click (or
    /// auxclick) on the element the press began on, and follows a link.
    PagePointerUp {
        tab: TabId,
        x: f32,
        y: f32,
        button: u8,
    },
    /// The secondary button was clicked on the page at (x, y). The engine asks the
    /// page whether it draws its own menu, and reports the result as `ContextMenu`.
    PageContextMenu {
        tab: TabId,
        x: f32,
        y: f32,
    },
    /// The pointer moved over the page, at (x, y) in page content coordinates.
    /// The engine updates `:hover` and runs the page's mouse-move listeners. While a button
    /// is held the point may be outside the page's area.
    PagePointerMove {
        tab: TabId,
        x: f32,
        y: f32,
    },
    /// The modifier keys that are down changed, for the pointer events that follow.
    PageModifiers {
        tab: TabId,
        modifiers: KeyModifiers,
    },
    /// A wheel turn of `dy` pixels (positive is down) over the page at (x, y).
    /// The engine runs the page's wheel listeners and, unless one prevents
    /// it, scrolls the document; the new offset comes with the frame.
    PageWheel {
        tab: TabId,
        x: f32,
        y: f32,
        dy: f32,
    },
    /// Whether pages prefer a dark colour scheme (`prefers-color-scheme`), for every tab.
    PagePrefersDark {
        dark: bool,
    },
    /// Sets the page's zoom factor (1 is normal size). The engine clamps it.
    PageZoom {
        tab: TabId,
        factor: f32,
    },
    /// Scrolls the document by `dy` pixels, kept within the page (keyboard).
    PageScroll {
        tab: TabId,
        dy: f32,
    },
    /// A key pressed (`pressed`) or released on the page, by its DOM `key` and
    /// `code`. The engine runs the page's key listeners and default actions.
    PageKey {
        tab: TabId,
        key: String,
        code: String,
        modifiers: KeyModifiers,
        pressed: bool,
    },
    /// Committed text that did not come from a key press, such as a paste.
    /// Chooses option `index` of the page's open `<select>` popup.
    PageSelectChoose {
        tab: TabId,
        index: usize,
    },
    PageText {
        tab: TabId,
        text: String,
    },
    /// A step of an IME composition in the page's focused field.
    PageComposition {
        tab: TabId,
        composition: Composition,
    },
}

/// Modifier keys held during a page key event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct KeyModifiers {
    pub alt: bool,
    pub ctrl: bool,
    pub meta: bool,
    pub shift: bool,
}

/// A step of an IME composition in the page's focused field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Composition {
    /// The composition started.
    Start,
    /// The uncommitted text is now this.
    Update(String),
    /// The composition committed this text.
    End(String),
}

/// What the user did to a form control.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlAction {
    /// Clicked it (checkbox, radio button, button).
    Activate,
    /// Typed: the field's whole text is now this.
    SetValue(String),
    /// Pressed Enter in it: submit its form.
    Submit,
}

/// One option of a `<select>` popup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SelectOption {
    pub label: String,
    /// Not choosable.
    pub disabled: bool,
    /// The label of the `<optgroup>` it is in, if any.
    pub group: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    NavigationStarted {
        tab: TabId,
        generation: u64,
    },
    NavigationCommitted {
        tab: TabId,
        generation: u64,
        url: String,
    },
    TitleChanged {
        tab: TabId,
        generation: u64,
        title: String,
    },
    NavigationFinished {
        tab: TabId,
        generation: u64,
    },
    LoadFailed {
        tab: TabId,
        generation: u64,
        message: String,
    },
    /// The page's scripts used too much memory and were stopped. Other tabs keep running.
    MemoryStopped {
        tab: TabId,
        generation: u64,
    },
    /// The view is gone; whatever it was showing is lost.
    ViewCrashed {
        tab: TabId,
    },
    /// New pixels for a tab the engine draws itself.
    FrameReady {
        tab: TabId,
    },
    /// The page asked for a new window (`target=_blank`, `window.open`).
    /// Rune opens it as a tab instead, in the background when `background` is set.
    OpenTabRequested {
        tab: TabId,
        url: String,
        background: bool,
    },
    /// The page's context menu request was answered. `prevented` means the page
    /// drew its own menu, so Rune shows none; `link` is the link under the pointer.
    /// `selection` is the page's selected text (empty when none) and `field` says the
    /// pointer is in a text field.
    ContextMenu {
        tab: TabId,
        prevented: bool,
        link: Option<String>,
        selection: String,
        field: bool,
    },
    /// The middle button went down on the page at (x, y). Rune opens the link
    /// under it in a background tab unless the page prevented the press.
    MiddlePressed {
        tab: TabId,
        x: f32,
        y: f32,
        prevented: bool,
    },
    /// The page put text on the clipboard (Ctrl+C or Ctrl+X in the page).
    PageCopied {
        tab: TabId,
        text: String,
    },
    /// The page asks for the clipboard's text to be typed into it (Ctrl+V).
    PasteRequested {
        tab: TabId,
    },
    /// A `<select>` was clicked: the window shows a popup of `options` with `selected` marked,
    /// anchored at `rect` (page content coordinates). The choice goes back as `PageSelectChoose`.
    SelectPopup {
        tab: TabId,
        generation: u64,
        options: Vec<SelectOption>,
        selected: usize,
        rect: [f32; 4],
    },
    /// A browser shortcut pressed while the page had keyboard focus. The
    /// engine kept it from the page; the window carries it out.
    Shortcut {
        tab: TabId,
        shortcut: crate::browser::shortcuts::Shortcut,
    },
    /// A message from the page's scripts: `console.*` or a script error.
    Console {
        tab: TabId,
        level: String,
        message: String,
    },
    /// What the developer tools asked for.
    Inspected {
        tab: TabId,
        reply: inspect::InspectReply,
    },
    /// The page's icon.
    FaviconChanged {
        tab: TabId,
        generation: u64,
        icon: crate::browser::Favicon,
    },
    /// A file started downloading to `path` (empty when the engine cannot
    /// tell yet).
    DownloadStarted {
        tab: TabId,
        url: String,
        path: std::path::PathBuf,
    },
    /// A download ended; `path` is where the file landed, if it did.
    DownloadFinished {
        tab: TabId,
        url: String,
        path: Option<std::path::PathBuf>,
        success: bool,
    },
    /// The page's script asked to load `url` (`location.href = ...`). With
    /// `replace`, the new page takes the current history entry.
    PageNavigation {
        tab: TabId,
        generation: u64,
        url: String,
        replace: bool,
    },
    /// The page sent a form: `url` answers it, in a new tab when `new_tab` is set.
    FormSubmitted {
        tab: TabId,
        generation: u64,
        url: String,
        post: FormPost,
        new_tab: bool,
    },
    /// The page changed its address without loading (`history.pushState`,
    /// a fragment change): the address bar and history follow.
    PageUrlChanged {
        tab: TabId,
        generation: u64,
        url: String,
        replace: bool,
    },
    /// The page asked to move `delta` entries through the tab's history.
    HistoryStep {
        tab: TabId,
        generation: u64,
        delta: i32,
    },
}

impl EngineEvent {
    pub fn tab(&self) -> TabId {
        match self {
            Self::NavigationStarted { tab, .. }
            | Self::NavigationCommitted { tab, .. }
            | Self::TitleChanged { tab, .. }
            | Self::NavigationFinished { tab, .. }
            | Self::LoadFailed { tab, .. }
            | Self::MemoryStopped { tab, .. }
            | Self::FaviconChanged { tab, .. }
            | Self::ViewCrashed { tab }
            | Self::FrameReady { tab }
            | Self::OpenTabRequested { tab, .. }
            | Self::ContextMenu { tab, .. }
            | Self::PageCopied { tab, .. }
            | Self::PasteRequested { tab }
            | Self::SelectPopup { tab, .. }
            | Self::MiddlePressed { tab, .. }
            | Self::Shortcut { tab, .. }
            | Self::Console { tab, .. }
            | Self::Inspected { tab, .. }
            | Self::DownloadStarted { tab, .. }
            | Self::DownloadFinished { tab, .. }
            | Self::PageNavigation { tab, .. }
            | Self::FormSubmitted { tab, .. }
            | Self::PageUrlChanged { tab, .. }
            | Self::HistoryStep { tab, .. } => *tab,
        }
    }

    /// The navigation this event belongs to; `None` for view-level events.
    pub fn generation(&self) -> Option<u64> {
        match self {
            Self::NavigationStarted { generation, .. }
            | Self::NavigationCommitted { generation, .. }
            | Self::TitleChanged { generation, .. }
            | Self::NavigationFinished { generation, .. }
            | Self::LoadFailed { generation, .. }
            | Self::MemoryStopped { generation, .. }
            | Self::FaviconChanged { generation, .. }
            | Self::PageNavigation { generation, .. }
            | Self::FormSubmitted { generation, .. }
            | Self::PageUrlChanged { generation, .. }
            | Self::HistoryStep { generation, .. }
            | Self::SelectPopup { generation, .. } => Some(*generation),
            Self::ViewCrashed { .. }
            | Self::FrameReady { .. }
            | Self::OpenTabRequested { .. }
            | Self::ContextMenu { .. }
            | Self::PageCopied { .. }
            | Self::PasteRequested { .. }
            | Self::MiddlePressed { .. }
            | Self::Shortcut { .. }
            | Self::Console { .. }
            | Self::Inspected { .. }
            | Self::DownloadStarted { .. }
            | Self::DownloadFinished { .. } => None,
        }
    }
}

/// A web engine adapter. Lives on the UI thread; its own work runs wherever
/// it likes and reports back through the [`EventSink`] it was given.
pub trait Engine {
    fn name(&self) -> &'static str;

    fn capabilities(&self) -> EngineCapabilities;

    /// Must not block: start the work and return.
    fn handle(&mut self, command: EngineCommand);
}

type Waker = Arc<dyn Fn() + Send + Sync>;
type Overflow = Arc<Mutex<VecDeque<EngineEvent>>>;

/// Where an engine sends its events. Cheap to clone and usable from any
/// thread. The queue is bounded: [`EventSink::send`] blocks when it is
/// full, which pushes back on engine threads instead of growing without
/// limit or dropping events. Engines calling from the UI thread use
/// [`EventSink::post`], which never blocks.
#[derive(Clone)]
pub struct EventSink {
    tx: SyncSender<EngineEvent>,
    overflow: Overflow,
    waker: Option<Waker>,
}

impl EventSink {
    /// From an engine thread. Returns false once the controller side is gone.
    pub fn send(&self, event: EngineEvent) -> bool {
        let sent = self.tx.send(event).is_ok();
        self.wake(sent)
    }

    /// From the UI thread, which drains the queue and so must never wait
    /// on it. When the queue is full the event waits in an overflow list
    /// that is drained after it, keeping this sender's order.
    pub fn post(&self, event: EngineEvent) -> bool {
        let mut overflow = lock(&self.overflow);
        let sent = if overflow.is_empty() {
            match self.tx.try_send(event) {
                Ok(()) => true,
                Err(TrySendError::Full(event)) => {
                    overflow.push_back(event);
                    true
                }
                Err(TrySendError::Disconnected(_)) => false,
            }
        } else {
            overflow.push_back(event);
            true
        };
        drop(overflow);
        self.wake(sent)
    }

    fn wake(&self, sent: bool) -> bool {
        if sent && let Some(wake) = &self.waker {
            wake();
        }
        sent
    }
}

/// The receiving end, read on the UI thread.
pub struct EventQueue {
    rx: Receiver<EngineEvent>,
    overflow: Overflow,
}

impl EventQueue {
    pub fn try_recv(&self) -> Option<EngineEvent> {
        self.rx
            .try_recv()
            .ok()
            .or_else(|| lock(&self.overflow).pop_front())
    }
}

fn lock(overflow: &Overflow) -> MutexGuard<'_, VecDeque<EngineEvent>> {
    overflow.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A bounded event queue. `waker` runs after every send, from the sending
/// thread, to get the UI to drain the queue.
pub fn event_queue(capacity: usize, waker: Option<Waker>) -> (EventSink, EventQueue) {
    let (tx, rx) = sync_channel(capacity);
    let overflow = Overflow::default();
    let sink = EventSink {
        tx,
        overflow: Arc::clone(&overflow),
        waker,
    };
    (sink, EventQueue { rx, overflow })
}

/// Stands in when the build has no web engine: every load fails with a
/// message saying so.
pub struct NoEngine {
    sink: EventSink,
}

impl NoEngine {
    pub fn new(sink: EventSink) -> Self {
        Self { sink }
    }
}

impl Engine for NoEngine {
    fn name(&self) -> &'static str {
        "none"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities::default()
    }

    fn handle(&mut self, command: EngineCommand) {
        if let EngineCommand::Navigate {
            tab, generation, ..
        } = command
        {
            self.sink.send(EngineEvent::LoadFailed {
                tab,
                generation,
                message: "This build has no web engine.".to_string(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn post_never_blocks_and_keeps_order() {
        let (sink, queue) = event_queue(2, None);
        let tab = TabId::new(1);
        for generation in 0..5 {
            assert!(sink.post(EngineEvent::NavigationFinished { tab, generation }));
        }
        let got: Vec<u64> = std::iter::from_fn(|| queue.try_recv())
            .filter_map(|e| e.generation())
            .collect();
        assert_eq!(got, [0, 1, 2, 3, 4]);
    }
}
