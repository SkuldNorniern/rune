//! The boundary between Rune and a web engine.
//!
//! Rune sends [`EngineCommand`]s; the engine answers with [`EngineEvent`]s
//! through an [`EventSink`]. Navigation events carry the generation of the
//! navigation they belong to so the controller can drop stale ones.

#[cfg(feature = "celeris")]
pub mod celeris;
pub mod fake;

use std::sync::Arc;
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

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

#[derive(Clone, Debug, PartialEq)]
pub enum EngineCommand {
    CreateView {
        tab: TabId,
    },
    Navigate {
        tab: TabId,
        generation: u64,
        url: String,
    },
    Stop {
        tab: TabId,
    },
    Resize {
        tab: TabId,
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
    /// The view is gone; whatever it was showing is lost.
    ViewCrashed {
        tab: TabId,
    },
    /// New pixels for a tab the engine draws itself.
    FrameReady {
        tab: TabId,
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
            | Self::ViewCrashed { tab }
            | Self::FrameReady { tab } => *tab,
        }
    }

    /// The navigation this event belongs to; `None` for view-level events.
    pub fn generation(&self) -> Option<u64> {
        match self {
            Self::NavigationStarted { generation, .. }
            | Self::NavigationCommitted { generation, .. }
            | Self::TitleChanged { generation, .. }
            | Self::NavigationFinished { generation, .. }
            | Self::LoadFailed { generation, .. } => Some(*generation),
            Self::ViewCrashed { .. } | Self::FrameReady { .. } => None,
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

/// Where an engine sends its events. Cheap to clone and usable from any
/// thread. The queue is bounded: a sender blocks when it is full, which
/// pushes back on engine threads instead of growing without limit or
/// dropping events. Never send from the UI thread into a full queue.
#[derive(Clone)]
pub struct EventSink {
    tx: SyncSender<EngineEvent>,
    waker: Option<Waker>,
}

impl EventSink {
    /// Returns false once the controller side is gone.
    pub fn send(&self, event: EngineEvent) -> bool {
        let sent = self.tx.send(event).is_ok();
        if sent && let Some(wake) = &self.waker {
            wake();
        }
        sent
    }
}

/// A bounded event queue. `waker` runs after every send, from the sending
/// thread, to get the UI to drain the queue.
pub fn event_queue(capacity: usize, waker: Option<Waker>) -> (EventSink, Receiver<EngineEvent>) {
    let (tx, rx) = sync_channel(capacity);
    (EventSink { tx, waker }, rx)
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
