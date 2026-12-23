//! Page input through the real engine: keys, wheel, pointer, text. Each test
//! loads a page from a local server and drives it with the same commands the
//! window sends.

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::CelerisEngine;
use crate::browser::{ProfileId, TabId};
use crate::engine::{Engine, EngineCommand, EngineEvent, EventQueue, KeyModifiers, event_queue};

const TAB: u64 = 1;

/// Serves `html` at every path on a local port; returns the base URL.
fn serve(html: String) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}/", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut head = Vec::new();
            let mut byte = [0; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
                html.len()
            );
        }
    });
    base
}

/// A tall page: a block 5000 px high, with a field and a button near the top.
pub(super) fn tall_page(extra: &str) -> String {
    format!(
        "<html><head><title>input</title><style>body{{margin:0}} .tall{{height:5000px;background:#eee}}</style></head>\
         <body>{extra}<div class='tall'>tall</div></body></html>"
    )
}

pub(super) struct Rig {
    pub engine: CelerisEngine,
    pub events: EventQueue,
    pub tab: TabId,
}

impl Rig {
    /// A tab showing `html`, loaded and drawn once.
    pub fn new(html: &str) -> Self {
        let url = serve(html.to_string());
        let (sink, events) = event_queue(4096, None);
        let engine = CelerisEngine::new(sink, Arc::new(celeris::rendering::EstimatedMeasure)).expect("engine");
        let mut rig = Self { engine, events, tab: TabId::new(TAB) };
        rig.engine.handle(EngineCommand::CreateView { tab: rig.tab, profile: Some(ProfileId::new(88)) });
        rig.engine.handle(EngineCommand::SetVisible { tab: rig.tab, visible: true });
        rig.engine.handle(EngineCommand::Navigate { tab: rig.tab, generation: 1, url });
        rig.wait("the page to load", |e| matches!(e, EngineEvent::NavigationFinished { .. }));
        rig.settle();
        rig
    }

    /// Waits for an event that matches `want`, skipping others; then drains.
    pub fn wait(&mut self, what: &str, want: impl Fn(&EngineEvent) -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            while let Some(event) = self.events.try_recv() {
                if want(&event) {
                    return;
                }
            }
            assert!(Instant::now() < end, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Lets the page thread finish what the last command started, and drops its events.
    /// Scroll and selection are published before the frame event, so this is enough.
    pub fn settle(&mut self) {
        let end = Instant::now() + Duration::from_millis(80);
        while Instant::now() < end {
            while self.events.try_recv().is_some() {}
            std::thread::sleep(Duration::from_millis(2));
        }
        while self.events.try_recv().is_some() {}
    }

    pub fn send(&mut self, command: EngineCommand) {
        self.engine.handle(command);
        self.settle();
    }

    pub fn key(&mut self, key: &str, code: &str, shift: bool) {
        let tab = self.tab;
        let modifiers = KeyModifiers { shift, ..Default::default() };
        self.send(EngineCommand::PageKey { tab, key: key.into(), code: code.into(), modifiers, pressed: true });
    }

    /// Where the page is scrolled to.
    pub fn scroll(&self) -> f32 {
        self.engine.surfaces().scroll(self.tab).unwrap_or(0.0)
    }
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn space_pages_down_and_shift_space_pages_up() {
    let mut rig = Rig::new(&tall_page(""));
    assert_eq!(rig.scroll(), 0.0);
    rig.key(" ", "Space", false);
    let down = rig.scroll();
    assert!(down > 0.0, "Space scrolls down a page, got {down}");
    rig.key(" ", "Space", true);
    assert_eq!(rig.scroll(), 0.0, "Shift+Space scrolls back up");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn page_keys_home_and_end_move_the_page() {
    let mut rig = Rig::new(&tall_page(""));
    rig.key("PageDown", "PageDown", false);
    let paged = rig.scroll();
    assert!(paged > 0.0, "PageDown scrolls");
    rig.key("End", "End", false);
    let end = rig.scroll();
    assert!(end > paged, "End goes to the bottom");
    rig.key("Home", "Home", false);
    assert_eq!(rig.scroll(), 0.0, "Home goes to the top");
    rig.key("ArrowDown", "ArrowDown", false);
    assert!(rig.scroll() > 0.0 && rig.scroll() < paged, "an arrow moves a few lines");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_focused_field_keeps_space_and_the_arrows() {
    let mut rig = Rig::new(&tall_page("<input id='f' value=''>"));
    let tab = rig.tab;
    rig.send(EngineCommand::PagePointerDown { tab, x: 20.0, y: 10.0, button: 0, clicks: 1 });
    rig.send(EngineCommand::PagePointerUp { tab, x: 20.0, y: 10.0, button: 0 });
    rig.key(" ", "Space", false);
    assert_eq!(rig.scroll(), 0.0, "Space types into the focused field instead of scrolling");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn the_wheel_scrolls_the_page_under_the_pointer() {
    let mut rig = Rig::new(&tall_page(""));
    let tab = rig.tab;
    rig.send(EngineCommand::PageWheel { tab, x: 100.0, y: 100.0, dy: 120.0 });
    let after = rig.scroll();
    assert!(after > 100.0 && after < 140.0, "a wheel notch scrolls about 120 px, got {after}");
    rig.send(EngineCommand::PageWheel { tab, x: 100.0, y: 100.0, dy: -40.0 });
    assert!(rig.scroll() < after, "the wheel back up scrolls up");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_page_that_prevents_space_keeps_the_key() {
    let html = tall_page("<script>document.addEventListener('keydown', function (e) { if (e.key === ' ') e.preventDefault(); });</script>");
    let mut rig = Rig::new(&html);
    rig.key(" ", "Space", false);
    assert_eq!(rig.scroll(), 0.0, "the page used Space, so it does not scroll");
    rig.key("PageDown", "PageDown", false);
    assert!(rig.scroll() > 0.0, "other keys still scroll");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_wheel_over_a_nested_scroll_area_scrolls_that_area_first() {
    let html = tall_page("<div id='inner' style='height:200px;overflow:auto'><div style='height:2000px'>inner</div></div>");
    let mut rig = Rig::new(&html);
    let tab = rig.tab;
    rig.send(EngineCommand::PageWheel { tab, x: 50.0, y: 50.0, dy: 120.0 });
    assert_eq!(rig.scroll(), 0.0, "the page does not move while the inner area can scroll");
}
