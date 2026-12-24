//! Opening and closing tabs must give their memory back.
//!
//! The heap count is process-wide, so run it alone:
//! `cargo test --lib closed_tabs -- --ignored`

use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::CelerisEngine;
use crate::browser::{ProfileId, TabId};
use crate::engine::{Engine, EngineCommand, EngineEvent, EventQueue, event_queue};
use crate::test_alloc::live_bytes;

/// A page with styles, a script that builds DOM, and enough text to lay out.
const PAGE: &str = "<html><head><title>leak</title><style>p{color:#336;margin:4px} .big{font-size:20px}</style></head>\
<body><h1>Leak check</h1><div id='root'></div><script>\
var root = document.getElementById('root');\
for (var i = 0; i < 200; i++) { var p = document.createElement('p'); p.setAttribute('class', i % 2 ? 'big' : ''); p.textContent = 'line ' + i; root.appendChild(p); }\
console.log('built');</script>\
<p>Lorem ipsum dolor sit amet, consectetur adipiscing elit, sed do eiusmod tempor incididunt ut labore.</p></body></html>";

fn serve() -> String {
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
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{PAGE}",
                PAGE.len()
            );
        }
    });
    base
}

fn wait(what: &str, mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !ready() {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// Opens a tab, loads the page, shows and hides it, and closes it.
fn cycle(engine: &mut CelerisEngine, events: &EventQueue, tab: TabId, url: &str) {
    engine.handle(EngineCommand::CreateView {
        tab,
        profile: Some(ProfileId::new(77)),
    });
    engine.handle(EngineCommand::SetVisible { tab, visible: true });
    engine.handle(EngineCommand::Navigate {
        tab,
        generation: 1,
        url: url.to_string(),
        post: None,
    });
    wait("the page to load", || {
        std::iter::from_fn(|| events.try_recv())
            .any(|event| matches!(event, EngineEvent::NavigationFinished { tab: t, .. } if t == tab))
    });
    engine.handle(EngineCommand::SetVisible { tab, visible: false });
    engine.handle(EngineCommand::CloseView { tab });
}

#[test]
#[ignore = "counts the whole process heap; run alone with --ignored"]
fn closed_tabs_give_their_memory_back() {
    let url = serve();
    let (sink, events) = event_queue(1024, None);
    let mut engine =
        CelerisEngine::new(sink, Arc::new(celeris::rendering::EstimatedMeasure)).expect("engine");

    // Warm up lazily built statics: TLS, fonts, the profile's network.
    for tab in 1..=3 {
        cycle(&mut engine, &events, TabId::new(tab), &url);
    }
    wait("page threads to end", || engine.live_pages() == 0);
    while events.try_recv().is_some() {}
    let before = live_bytes();

    const TABS: u64 = 40;
    for tab in 100..100 + TABS {
        cycle(&mut engine, &events, TabId::new(tab), &url);
    }
    wait("page threads to end", || engine.live_pages() == 0);
    while events.try_recv().is_some() {}
    let after = live_bytes();

    let per_tab = (after - before) / TABS as isize;
    eprintln!("heap before {before} B, after {after} B, {per_tab} B per closed tab");
    assert!(
        per_tab < 4 * 1024,
        "each closed tab kept {per_tab} bytes (before {before}, after {after})"
    );
}
