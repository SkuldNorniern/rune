//! Profiles must not share site data. Real WebViews against a local server:
//! one profile sets a cookie, then each identity reports what it can see.
//!
//! ```text
//! cargo test --lib isolation -- --ignored --test-threads=1
//! ```

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use aurea::Window;

use super::SystemEngine;
use crate::browser::{ProfileId, TabId};
use crate::engine::{Engine, EngineCommand, EngineEvent, EventQueue, event_queue};

/// Serves `/set`, which sets a cookie, and `/check`, which puts the
/// cookies it can see in its title.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let base = format!("http://{}", listener.local_addr().expect("address"));
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut request = String::new();
            if reader.read_line(&mut request).is_err() {
                continue;
            }
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 2) {
                line.clear();
            }
            let (headers, body) = if request.starts_with("GET /set") {
                (
                    "Set-Cookie: rune_isolation=1; Path=/\r\n",
                    "<title>set</title>",
                )
            } else {
                (
                    "",
                    "<title>wait</title><script>document.title = 'cookie=' + document.cookie</script>",
                )
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let mut stream = stream;
            let _ = stream.write_all(response.as_bytes());
        }
    });
    base
}

fn temp_root() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rune-isolation-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// One engine, as one window has, with views under different profiles.
struct Probe {
    window: Rc<Window>,
    engine: SystemEngine,
    events: EventQueue,
    generation: u64,
}

impl Probe {
    fn new(window: &Rc<Window>) -> Self {
        let (sink, events) = event_queue(64, None);
        let engine = SystemEngine::with_data_root(Rc::clone(window), sink, Some(temp_root()));
        Self {
            window: Rc::clone(window),
            engine,
            events,
            generation: 0,
        }
    }

    fn view(&mut self, tab: u64, profile: Option<ProfileId>) -> TabId {
        let tab = TabId::new(tab);
        self.engine
            .handle(EngineCommand::CreateView { tab, profile });
        tab
    }

    /// Loads `url` in `tab` and returns its first title starting with `prefix`.
    fn title(&mut self, tab: TabId, url: &str, prefix: &str) -> Option<String> {
        self.generation += 1;
        self.engine.handle(EngineCommand::Navigate {
            tab,
            generation: self.generation,
            url: url.to_string(),
        });
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            let _ = self.window.poll_events();
            while let Some(event) = self.events.try_recv() {
                if let EngineEvent::TitleChanged {
                    tab: from, title, ..
                } = event
                    && from == tab
                    && title.starts_with(prefix)
                {
                    return Some(title);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        None
    }
}

#[test]
#[ignore = "creates real WebViews; run with --ignored"]
fn profiles_and_private_views_do_not_share_cookies() {
    let base = serve();
    let window = Rc::new(Window::new("isolation", 400, 300).expect("window"));
    window.show();
    let mut probe = Probe::new(&window);
    let first = probe.view(1, Some(ProfileId::new(1)));
    let second = probe.view(2, Some(ProfileId::new(2)));
    let private = probe.view(3, None);

    assert!(probe.title(first, &format!("{base}/set"), "set").is_some());
    let check = format!("{base}/check");
    assert_eq!(
        probe.title(first, &check, "cookie=").as_deref(),
        Some("cookie=rune_isolation=1"),
        "the profile that set the cookie sees it"
    );
    assert_eq!(
        probe.title(second, &check, "cookie=").as_deref(),
        Some("cookie=")
    );
    assert_eq!(
        probe.title(private, &check, "cookie=").as_deref(),
        Some("cookie=")
    );
}
