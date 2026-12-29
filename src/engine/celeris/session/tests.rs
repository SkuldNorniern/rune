use super::super::CelerisEngine;
use celeris::rendering::DisplayList;
use super::*;
use crate::engine::{Engine, EngineCommand, EventQueue, KeyModifiers, event_queue};
use std::io::{Read, Write};
use std::time::{Duration, Instant};

const TAB: TabId = TabId::new(1);

fn wait(mut ready: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(8);
    while !ready() {
        assert!(Instant::now() < end, "page worker did not respond");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn request(stream: &mut std::net::TcpStream) {
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let mut bytes = Vec::new();
    let mut buffer = [0; 1024];
    while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
        let count = stream.read(&mut buffer).unwrap();
        assert!(count > 0);
        bytes.extend_from_slice(&buffer[..count]);
    }
}

fn serve(body: String) -> (String, std::thread::JoinHandle<()>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        request(&mut stream);
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (url, server)
}

fn rig() -> (CelerisEngine, EventQueue) {
    let (sink, events) = event_queue(256, None);
    let mut engine =
        CelerisEngine::new(sink, Arc::new(celeris::rendering::EstimatedMeasure)).unwrap();
    engine.handle(EngineCommand::CreateView {
        tab: TAB,
        profile: None,
    });
    (engine, events)
}

fn navigate(engine: &mut CelerisEngine, generation: u64, url: String) {
    engine.handle(EngineCommand::Navigate {
        tab: TAB,
        generation,
        url,
        post: None,
    });
}

fn resize(engine: &mut CelerisEngine, width: u32) {
    engine.handle(EngineCommand::Resize {
        tab: TAB,
        x: 0,
        y: 0,
        width,
        height: 600,
    });
}

fn finished(events: &EventQueue, generation: u64) -> Vec<EngineEvent> {
    let mut result = Vec::new();
    wait(|| {
        while let Some(event) = events.try_recv() {
            result.push(event);
        }
        result.iter().any(|event| matches!(event, EngineEvent::NavigationFinished { generation: found, .. } if *found == generation))
    });
    result
}

fn lines(list: &DisplayList) -> usize {
    list.items()
        .iter()
        .filter(|item| matches!(item, celeris::rendering::DisplayItem::Text { .. }))
        .count()
}

#[test]
fn liora_dom_mutations_are_published_and_survive_retained_page_resize() {
    let (url, server) = serve(
        "<html><body><p id='target'></p><script>var target=document.getElementById('target'); target.setAttribute('style','color:green;font-size:32px'); target.insertAdjacentText('beforeend','Live DOM'); console.log('mutated');</script></body></html>".into()
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 200);
    navigate(&mut engine, 1, url);
    let output = finished(&events, 1);
    server.join().unwrap();
    assert!(output.iter().any(|event| matches!(event, EngineEvent::Console { message, .. } if message == "mutated")));
    let first = engine.surfaces().frame(TAB).unwrap();
    let verify = |frame: &DisplayList| assert!(frame.items().iter().any(|item| matches!(item,
        celeris::rendering::DisplayItem::Text { content, color, style, .. }
        if content == "Live DOM" && color.rgba() == (0,128,0,255) && style.size == 32.0)));
    verify(&first);
    resize(&mut engine, 800);
    wait(|| engine.surfaces().frame(TAB).is_some_and(|frame| !Arc::ptr_eq(&frame, &first)));
    verify(&engine.surfaces().frame(TAB).unwrap());
    while let Some(event) = events.try_recv() {
        assert!(!matches!(event, EngineEvent::Console { .. }));
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn resize_reflows_a_retained_document_and_stop_keeps_the_committed_page() {
    let (url, server) = serve(format!(
        "<html><body><script>console.log('once');</script><p>{}</p></body></html>",
        "word ".repeat(80)
    ));
    let (mut engine, events) = rig();
    resize(&mut engine, 200);
    navigate(&mut engine, 1, url);
    let first = finished(&events, 1);
    server.join().unwrap();
    assert_eq!(
        first
            .iter()
            .filter(
                |event| matches!(event, EngineEvent::Console { message, .. } if message == "once")
            )
            .count(),
        1
    );
    let narrow = engine.surfaces().frame(TAB).unwrap();
    resize(&mut engine, 1000);
    wait(|| {
        engine
            .surfaces()
            .frame(TAB)
            .is_some_and(|frame| lines(&frame) < lines(&narrow))
    });
    while let Some(event) = events.try_recv() {
        assert!(!matches!(
            event,
            EngineEvent::NavigationStarted { .. } | EngineEvent::Console { .. }
        ));
    }
    engine.handle(EngineCommand::Stop {
        tab: TAB,
        generation: 2,
    });
    resize(&mut engine, 200);
    wait(|| {
        engine
            .surfaces()
            .frame(TAB)
            .is_some_and(|frame| lines(&frame) == lines(&narrow))
    });
    let tx = engine.views[&TAB].tx.clone();
    engine.handle(EngineCommand::CloseView { tab: TAB });
    wait(|| tx.is_closed());
    assert!(engine.surfaces().frame(TAB).is_none());
}

#[test]
fn stop_close_and_replacement_cancel_an_inflight_http_request() {
    for action in 0..3 {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (closed_tx, closed_rx) = std::sync::mpsc::channel();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            request(&mut stream);
            ready_tx.send(()).unwrap();
            let result = stream.read(&mut [0; 1]);
            closed_tx
                .send(
                    matches!(result, Ok(0))
                        || result.is_err_and(|error| {
                            error.kind() == std::io::ErrorKind::ConnectionReset
                        }),
                )
                .unwrap();
        });
        let (mut engine, events) = rig();
        navigate(&mut engine, 1, url);
        ready_rx.recv_timeout(Duration::from_secs(8)).unwrap();
        let tx = engine.views[&TAB].tx.clone();
        let mut replacement = None;
        match action {
            0 => engine.handle(EngineCommand::Stop {
                tab: TAB,
                generation: 2,
            }),
            1 => engine.handle(EngineCommand::CloseView { tab: TAB }),
            _ => {
                let (url, server) = serve("<p>replacement</p>".into());
                navigate(&mut engine, 2, url);
                replacement = Some(server);
            }
        }
        assert!(
            closed_rx.recv_timeout(Duration::from_secs(3)).unwrap(),
            "HTTP connection was not cancelled"
        );
        server.join().unwrap();
        if action == 1 {
            wait(|| tx.is_closed());
            assert!(engine.surfaces().frame(TAB).is_none());
        } else {
            if action == 0 {
                let (url, server) = serve("<p>replacement</p>".into());
                navigate(&mut engine, 2, url);
                replacement = Some(server);
            }
            let outcome = finished(&events, 2);
            assert!(!outcome.iter().any(|event| matches!(
                event,
                EngineEvent::NavigationCommitted { generation: 1, .. }
            )));
            assert!(engine.surfaces().frame(TAB).unwrap().items().iter().any(|item| matches!(item, celeris::rendering::DisplayItem::Text { content, .. } if content == "replacement")));
            replacement.unwrap().join().unwrap();
        }
    }
}

/// `/set` sets a cookie; any other path puts the cookies it got in its title.
fn serve_cookies() -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            let mut head = Vec::new();
            let mut byte = [0; 1];
            while !head.ends_with(b"\r\n\r\n") && stream.read(&mut byte).unwrap_or(0) == 1 {
                head.push(byte[0]);
            }
            let head = String::from_utf8_lossy(&head).to_string();
            let cookie = head
                .lines()
                .find_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("cookie").then(|| value.trim().to_string())
                })
                .unwrap_or_default();
            let (extra, body) = if head.starts_with("GET /set") {
                ("Set-Cookie: rune=1; Path=/\r\n", "<title>set</title>".to_string())
            } else {
                ("", format!("<title>cookie={cookie}</title>"))
            };
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn title_after(engine: &mut CelerisEngine, events: &EventQueue, tab: TabId, generation: u64, url: String) -> String {
    engine.handle(EngineCommand::Navigate { tab, generation, url, post: None });
    let mut title = None;
    wait(|| {
        while let Some(event) = events.try_recv() {
            if let EngineEvent::TitleChanged { tab: from, generation: g, title: t } = event
                && from == tab
                && g == generation
            {
                title = Some(t);
            }
        }
        title.is_some()
    });
    title.unwrap()
}

#[test]
fn tabs_of_one_profile_share_cookies_and_private_tabs_do_not() {
    let base = serve_cookies();
    let (sink, events) = event_queue(256, None);
    let mut engine =
        CelerisEngine::new(sink, Arc::new(celeris::rendering::EstimatedMeasure)).unwrap();
    let profile = Some(crate::browser::ProfileId::new(9001));
    let (first, second, private) = (TabId::new(11), TabId::new(12), TabId::new(13));
    for (tab, profile) in [(first, profile), (second, profile), (private, None)] {
        engine.handle(EngineCommand::CreateView { tab, profile });
    }
    assert_eq!(title_after(&mut engine, &events, first, 1, format!("{base}/set")), "set");
    let check = format!("{base}/check");
    assert_eq!(title_after(&mut engine, &events, first, 2, check.clone()), "cookie=rune=1");
    assert_eq!(title_after(&mut engine, &events, second, 1, check.clone()), "cookie=rune=1");
    assert_eq!(title_after(&mut engine, &events, private, 1, check), "cookie=");
}

#[test]
fn hidden_tabs_drop_their_picture_and_get_it_back_when_shown() {
    let (url, server) = serve("<html><body><p>Shown again</p></body></html>".into());
    let (mut engine, events) = rig();
    engine.handle(EngineCommand::SetVisible { tab: TAB, visible: true });
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let surfaces = engine.surfaces();
    assert!(surfaces.frame(TAB).is_some());

    engine.handle(EngineCommand::SetVisible { tab: TAB, visible: false });
    assert!(surfaces.frame(TAB).is_none(), "a hidden tab keeps no display list");

    engine.handle(EngineCommand::SetVisible { tab: TAB, visible: true });
    wait(|| surfaces.frame(TAB).is_some());
    assert!(lines(&surfaces.frame(TAB).unwrap()) > 0);
}

#[test]
fn a_live_page_timer_that_comes_due_after_load_repaints_the_page() {
    // Longer than the load-time drain waits for, so only the live pump runs it.
    let (url, server) = serve(
        "<html><body><p id='p'>early</p><script>setTimeout(function(){document.getElementById('p').textContent='late';},5100);</script></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let first = engine.surfaces().frame(TAB).unwrap();
    assert!(first.items().iter().any(|item| matches!(item,
        celeris::rendering::DisplayItem::Text { content, .. } if content == "early")));
    wait(|| {
        engine
            .surfaces()
            .frame(TAB)
            .is_some_and(|frame| frame.items().iter().any(|item| matches!(item,
                celeris::rendering::DisplayItem::Text { content, .. } if content == "late")))
    });
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_live_page_clock_keeps_repainting() {
    let (url, server) = serve(
        "<html><body><p id='p'>tick 0</p><script>var n=0;setInterval(function(){n++;document.getElementById('p').textContent='tick '+n;},150);</script></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let shows = |frame: &DisplayList, text: &str| frame.items().iter().any(|item| matches!(item,
        celeris::rendering::DisplayItem::Text { content, .. } if content == text));
    wait(|| engine.surfaces().frame(TAB).is_some_and(|frame| shows(&frame, "tick 3")));
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_click_on_a_link_asks_the_page_to_navigate() {
    let (url, server) = serve(
        "<html><body style='margin:0'><a href='/next' style='display:block;height:40px'>go</a></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let frame = engine.surfaces().frame(TAB).unwrap();
    let (x, y) = frame
        .items()
        .iter()
        .find_map(|item| match item {
            celeris::rendering::DisplayItem::Link { x, y, width, height, .. } => Some((x + width / 2.0, y + height / 2.0)),
            _ => None,
        })
        .expect("the link is in the frame");
    click_at(&mut engine, x, y);
    let mut navigated: Option<String> = None;
    wait(|| {
        while let Some(event) = events.try_recv() {
            if let EngineEvent::PageNavigation { url, .. } = event {
                navigated = Some(url);
            }
        }
        navigated.is_some()
    });
    assert!(navigated.unwrap().ends_with("/next"));
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Clicks the first text field of the loaded page, types `query` and presses Enter.
/// Returns where the page asked to go.
fn type_and_submit(engine: &mut CelerisEngine, events: &EventQueue, query: &str) -> String {
    use celeris::rendering::{ControlKind, DisplayItem};
    let frame = engine.surfaces().frame(TAB).unwrap();
    let (x, y) = frame
        .items()
        .iter()
        .find_map(|item| match item {
            DisplayItem::Control { kind: ControlKind::Text | ControlKind::TextArea, x, y, width, height, .. } => Some((x + width / 2.0, y + height / 2.0)),
            _ => None,
        })
        .expect("the text field is in the frame");
    click_at(engine, x, y);
    for ch in query.chars() {
        let key = ch.to_string();
        let code = format!("Key{}", ch.to_ascii_uppercase());
        for pressed in [true, false] {
            engine.handle(EngineCommand::PageKey {
                tab: TAB,
                key: key.clone(),
                code: code.clone(),
                modifiers: KeyModifiers::default(),
                pressed,
            });
        }
    }
    engine.handle(EngineCommand::PageKey {
        tab: TAB,
        key: "Enter".into(),
        code: "Enter".into(),
        modifiers: KeyModifiers::default(),
        pressed: true,
    });
    let mut navigated: Option<String> = None;
    wait(|| {
        while let Some(event) = events.try_recv() {
            if let EngineEvent::PageNavigation { url, .. } = event {
                navigated = Some(url);
            }
        }
        navigated.is_some()
    });
    navigated.unwrap()
}

#[test]
fn typed_keys_and_enter_submit_a_search_form_in_the_page() {
    let (url, server) = serve(
        "<html><body style='margin:0'><form action='/search'><input name='q' style='display:block;width:300px;height:30px'></form></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let navigated = type_and_submit(&mut engine, &events, "weather");
    assert!(navigated.ends_with("/search?q=weather"), "submitted to {navigated}");
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Needs the network: the real DuckDuckGo home page. Run with `--ignored`.
#[test]
#[ignore]
fn live_duckduckgo_search_box_submits_typed_text() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (mut engine, events) = rig();
    resize(&mut engine, 1100);
    navigate(&mut engine, 1, "https://duckduckgo.com".into());
    finished(&events, 1);
    let navigated = type_and_submit(&mut engine, &events, "weather");
    eprintln!("live search submitted to {navigated}");
    assert!(navigated.contains("q=weather"), "submitted to {navigated}");
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Needs the network. Opens `RUNE_CLICK_URL`, scrolls to the first link whose address contains
/// `RUNE_CLICK_LINK`, clicks it as the window does and prints what the page asked for.
#[test]
#[ignore]
fn live_click_on_a_link() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let _ = celeris::logger::init(std::env::var("RUNE_SHOT_LOG").ok().and_then(|level| level.parse().ok()).unwrap_or(log::LevelFilter::Warn));
    let (url, part) = (std::env::var("RUNE_CLICK_URL").unwrap(), std::env::var("RUNE_CLICK_LINK").unwrap());
    let (mut engine, events) = rig();
    resize(&mut engine, 1280);
    navigate(&mut engine, 1, url);
    let since = std::cell::Cell::new(std::time::Instant::now());
    let buffered = std::cell::Cell::new(false);
    let generation = std::cell::Cell::new(1);
    // The window's painting is what plays the videos.
    let mut screen = crate::engine::celeris::media::Screen::default();
    let mut told = 0;
    let mut settle = |engine: &mut CelerisEngine, seconds: u64| {
        let until = std::time::Instant::now() + Duration::from_secs(seconds);
        while std::time::Instant::now() < until {
            engine.handle(EngineCommand::PagePointerMove { tab: TAB, x: 3.0, y: 3.0 });
            while let Some(event) = events.try_recv() {
                let text = format!("{event:?}");
                eprintln!("{:.2} s event: {}", since.get().elapsed().as_secs_f32(), text.chars().take(40000).collect::<String>());
                // As the window does it: the page is taken where it asks to go.
                if let EngineEvent::PageNavigation { url, .. } = event {
                    generation.set(generation.get() + 1);
                    navigate(engine, generation.get(), url);
                }
            }
            let ready = engine.surfaces().media().report().iter().any(|(_, ranges)| ranges.iter().any(|(from, to)| to - from > 1.0));
            if ready && !buffered.replace(true) {
                eprintln!("{:.2} s a second of media is there", since.get().elapsed().as_secs_f32());
            }
            for _ in 0..6 {
                let mut raster = aurea::render::CpuRasterizer::with_size((8, 8));
                let mut ctx = aurea::render::Renderer::begin_frame(&mut raster).unwrap();
                screen.run_hidden(ctx.as_mut(), &engine.surfaces().media(), (0.0, 0.0)).unwrap();
                drop(ctx);
                std::thread::sleep(Duration::from_millis(16));
            }
            let now = since.get().elapsed().as_secs();
            if now != told {
                told = now;
                for (status, _) in engine.surfaces().media().report().iter().filter(|(status, _)| status.position > 0.0) {
                    eprintln!("{:.2} s playing at {:.2} of {:?}, picture {:?}, sound {}", since.get().elapsed().as_secs_f32(), status.position, status.duration, status.size, status.has_sound);
                }
            }
        }
    };
    settle(&mut engine, 12);
    buffered.set(false);
    let find = |engine: &CelerisEngine| {
        let frame = engine.surfaces().frame(TAB)?;
        frame.items().iter().find_map(|item| match item {
            celeris::rendering::DisplayItem::Link { x, y, width, height, href, .. } if href.contains(&part) && *width > 1.0 => {
                Some((x + width / 2.0, y + height / 2.0, href.to_string()))
            }
            _ => None,
        })
    };
    let (_, y, href) = find(&engine).expect("a link");
    eprintln!("link {href} at y {y}");
    if y > 560.0 {
        engine.handle(EngineCommand::PageWheel { tab: TAB, x: 600.0, y: 300.0, dy: y - 300.0 });
        settle(&mut engine, 2);
    }
    let (x, y, _) = find(&engine).expect("the link still there");
    let frame = engine.surfaces().frame(TAB).unwrap();
    eprintln!("click at {x},{y}: node {:?}", frame.node_at((x, y)));
    engine.handle(EngineCommand::PagePointerMove { tab: TAB, x, y });
    since.set(std::time::Instant::now());
    eprintln!("clicked");
    click_at(&mut engine, x, y);
    settle(&mut engine, std::env::var("RUNE_CLICK_WAIT").ok().and_then(|wait| wait.parse().ok()).unwrap_or(5));
    // A script to put to the page then; its answers are among the console's events.
    if let Some(source) = std::env::var("RUNE_CLICK_ASK").ok().and_then(|path| std::fs::read_to_string(path).ok()) {
        engine.handle(EngineCommand::Inspect { tab: TAB, ask: crate::engine::inspect::InspectAsk::Run { source, node: None } });
        settle(&mut engine, 2);
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// A press and release on the page at (x, y), as the window sends them.
fn click_at(engine: &mut CelerisEngine, x: f32, y: f32) {
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 0, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 0 });
}

#[test]
fn a_click_on_a_target_blank_link_asks_for_a_new_tab() {
    let (url, server) = serve(
        "<html><body style='margin:0'><a href='/popup' target='_blank' style='display:block;height:40px'>open</a></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let frame = engine.surfaces().frame(TAB).unwrap();
    let (x, y) = frame
        .items()
        .iter()
        .find_map(|item| match item {
            celeris::rendering::DisplayItem::Link { x, y, width, height, .. } => Some((x + width / 2.0, y + height / 2.0)),
            _ => None,
        })
        .expect("the link is in the frame");
    click_at(&mut engine, x, y);
    let mut opened: Option<(String, bool)> = None;
    wait(|| {
        while let Some(event) = events.try_recv() {
            if let EngineEvent::OpenTabRequested { url, background, .. } = event {
                opened = Some((url, background));
            }
        }
        opened.is_some()
    });
    let (url, background) = opened.unwrap();
    assert!(url.ends_with("/popup"), "{url}");
    assert!(!background);
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Needs the network: Wikipedia's own icon. Run with `--ignored`.
#[test]
#[ignore]
fn live_wikipedia_favicon_arrives() {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (mut engine, events) = rig();
    resize(&mut engine, 800);
    navigate(&mut engine, 1, "https://en.wikipedia.org/wiki/Main_Page".into());
    let mut icon = None;
    let end = Instant::now() + Duration::from_secs(30);
    while icon.is_none() && Instant::now() < end {
        while let Some(event) = events.try_recv() {
            if let EngineEvent::FaviconChanged { icon: found, .. } = event {
                icon = Some(found);
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let icon = icon.expect("wikipedia's icon arrives");
    eprintln!("live icon {}x{}", icon.width, icon.height);
    assert!(icon.width > 0 && icon.height > 0);
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

fn text_size(engine: &CelerisEngine) -> Option<f32> {
    engine.surfaces().frame(TAB)?.items().iter().find_map(|item| match item {
        celeris::rendering::DisplayItem::Text { style, content, .. } if content == "hello" => Some(style.size),
        _ => None,
    })
}

#[test]
fn zoom_scales_the_page_and_is_kept_per_tab() {
    let (url, server) = serve("<html><body style='margin:0'><p style='font-size:20px'>hello</p></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let before = text_size(&engine).expect("the text is in the frame");
    engine.handle(EngineCommand::PageZoom { tab: TAB, factor: 2.0 });
    wait(|| text_size(&engine).is_some_and(|size| (size - before * 2.0).abs() < 0.01));
    assert_eq!(engine.surfaces().zoom(TAB), 2.0);
    engine.handle(EngineCommand::PageZoom { tab: TAB, factor: 99.0 });
    assert_eq!(engine.surfaces().zoom(TAB), 5.0);
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Waits for the first event `matches` accepts.
fn next_event(events: &EventQueue, matches: impl Fn(&EngineEvent) -> bool) -> EngineEvent {
    let mut found = None;
    wait(|| {
        while let Some(event) = events.try_recv() {
            if found.is_none() && matches(&event) {
                found = Some(event);
            }
        }
        found.is_some()
    });
    found.unwrap()
}

/// The centre of the first link in the frame.
fn link_center(engine: &CelerisEngine) -> (f32, f32) {
    engine
        .surfaces()
        .frame(TAB)
        .unwrap()
        .items()
        .iter()
        .find_map(|item| match item {
            celeris::rendering::DisplayItem::Link { x, y, width, height, .. } => Some((x + width / 2.0, y + height / 2.0)),
            _ => None,
        })
        .expect("the link is in the frame")
}

#[test]
fn a_secondary_click_on_a_link_reports_the_link_for_the_menu() {
    let (url, server) = serve("<html><body style='margin:0'><a href='/next' style='display:block;height:40px'>go</a></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y) = link_center(&engine);
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 2, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 2 });
    engine.handle(EngineCommand::PageContextMenu { tab: TAB, x, y });
    match next_event(&events, |e| matches!(e, EngineEvent::ContextMenu { .. })) {
        EngineEvent::ContextMenu { prevented, link, .. } => {
            assert!(!prevented);
            assert!(link.is_some_and(|l| l.ends_with("/next")));
        }
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_page_that_prevents_its_context_menu_is_reported_as_prevented() {
    let (url, server) = serve(
        "<html><body style='margin:0'><p>text</p><script>document.addEventListener('contextmenu', function(e){ e.preventDefault(); });</script></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    engine.handle(EngineCommand::PageContextMenu { tab: TAB, x: 10.0, y: 10.0 });
    match next_event(&events, |e| matches!(e, EngineEvent::ContextMenu { .. })) {
        EngineEvent::ContextMenu { prevented, .. } => assert!(prevented),
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_middle_press_on_a_link_reaches_the_window() {
    let (url, server) = serve("<html><body style='margin:0'><a href='/next' style='display:block;height:40px'>go</a></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y) = link_center(&engine);
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 1, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 1 });
    match next_event(&events, |e| matches!(e, EngineEvent::MiddlePressed { .. })) {
        EngineEvent::MiddlePressed { prevented, .. } => assert!(!prevented),
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Loads `url` and prints, for each image the frame draws, whether its bytes arrived and
/// whether the painter decoded it. Needs the network; run with `--ignored --nocapture`.
fn report_page_images(url: &str) {
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (mut engine, events) = rig();
    resize(&mut engine, 1000);
    navigate(&mut engine, 1, url.into());
    let end = Instant::now() + Duration::from_secs(90);
    let mut loaded = false;
    while !loaded && Instant::now() < end {
        while let Some(event) = events.try_recv() {
            loaded |= matches!(event, EngineEvent::NavigationFinished { .. } | EngineEvent::LoadFailed { .. });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(loaded, "the page finished loading");
    let end = Instant::now() + Duration::from_secs(60);
    let mut decoded = None;
    while decoded.is_none() && Instant::now() < end {
        decoded = engine.surfaces().images(TAB).filter(|images| !images.is_empty());
        std::thread::sleep(Duration::from_millis(100));
    }
    let decoded = decoded.unwrap_or_default();
    let frame = engine.surfaces().frame(TAB).expect("the page has a frame");
    let (mut total, mut with_bytes, mut painted) = (0, 0, 0);
    for item in frame.items() {
        if let celeris::rendering::DisplayItem::Image { url, data, .. } = item {
            total += 1;
            let head = data.as_ref().map(|d| d.iter().take(4).copied().collect::<Vec<u8>>());
            with_bytes += usize::from(data.is_some());
            let ok = decoded.contains_key(url);
            painted += usize::from(ok);
            eprintln!("IMG decoded={ok} bytes={:?} head={head:02x?} {url}", data.as_ref().map(|d| d.len()));
        }
    }
    eprintln!("IMAGES items={total} with_bytes={with_bytes} decoded={painted}");
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
#[ignore]
fn live_wikipedia_image_formats() {
    report_page_images("https://en.wikipedia.org/wiki/Main_Page");
}

#[test]
#[ignore]
fn live_claude_login_image_formats() {
    report_page_images("https://claude.ai/login");
}

#[test]
fn a_webp_image_on_the_page_is_decoded_for_painting() {
    let html = format!("<html><body style='margin:0'><img src='data:image/webp;base64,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' width='61' height='37'></body></html>");
    let (url, server) = serve(html);
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let mut decoded = None;
    let end = Instant::now() + Duration::from_secs(10);
    while decoded.is_none() && Instant::now() < end {
        decoded = engine.surfaces().images(TAB).filter(|images| !images.is_empty());
        std::thread::sleep(Duration::from_millis(50));
    }
    let decoded = decoded.expect("the page's images are decoded");
    let key = decoded.keys().find(|key| key.starts_with("data:image/webp")).expect("the webp image is decoded");
    assert!(matches!(decoded.get(key).map(AsRef::as_ref), Some(super::super::PageImage::Raster(_))));
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_lossy_webp_image_on_the_page_is_decoded_for_painting() {
    let html = format!("<html><body style='margin:0'><img src='data:image/webp;base64,UklGRpwDAABXRUJQVlA4IJADAAAQFQCdASplAEMAPq1ImkmmJCIhNRZLUMAViWNdnN+XO5P/P432WSubCf+ec9xluUO1iWAqiGcAUYDZKPhSlBNfMeEgXVu2D+LupM6Mh3/QqsLtsxCX0P6MkPzU8XSB/3DuLh7elSiMIo0fMb5scIwKog1mxU/0ocaohnbYQV3nQPrJtBkABoj9ruacQ2/hUrX4crjJJupxOqvWqkhnwuEClyeGKvVxCEYrh/eL9nlI0QAA/vQphw36P44aUgUAr+4SH4i+xV6F2N9NLzy0kgZrdNVTilK8LQAstKIlm46kSbbUQMUOFFat0Ay2lq4BXOkwYnlBZQBiV9QZARi6K16IZxp0j3a4JYgB7u0IcyRvZ3d+Pw49KUHY4zyldNMGHktPUmURdF3U/vDkgQb3hVJHcB2y2AWVE56INovrTDvDJ/35YYGEQge8TLeksjbIhbdajKSEXXt1eTJEqnrjdnDFNrEQhGLUvCcxQX5my5sM2qKtqWgp2Ti+I0L8fnuDpJ4rg1A9FFsonhlo8hw6EWNauBLaMA93q5ErE5Bm3VtP+cgRzz0Tdmi2Fd/3R6nNca771poBtt0zW38aX/v/1kTkuvjYicZGbBpmoIcIE8P89b3eBRuV3Ng4iea39+m1IRrDVKp1g4fmm86HHBdFP/dWT/cnXr4Y4FPXt6YUcs0DC6csWhtLmw1gKIU3zWrxS5nUze9lvaSK09vWC1kiQhiB7nS1gHMTdQVo79b3j2w9Hdxu5uWkLWAxEAb8/i0KKdt9+x6lhvgCy/+XKi/jpMLux8o/PBx+Xns8EsZbikbe1ytg0xZiiN2fX/DgYE0PsTDRvDrO82Ozwq7a7lh0xFt0yroQE8TUwN1QQnO14Se2YhadlJlZS9IsXnovuXbraQaoXl3gwQ05C3dQT5CSUcWh0LVc/ky+qTq3brduIiP44c0UXPI96akoRQzlhK17ytY40EtJ3IBPolpnHeiArpqgQ/Ag6B+X7vofFRlZgiogW0jWiav3wc4Q8W8B+e3XmFXV51CdSBz7b8HBypmn2ePMqcfJrfpmQ9B3oTernEzFqp4azFNvJbnRlaEYzfqFbq7NgAIujMPe4fZqVmKnzU8aGTa++NpcU5wtWAAlmey111EO9skwXInZ+eW3m6WdkMmxei6vW6mXwvztzA8KkytpFit8WloSE1GI86/KwAK1mt+B1XoH9PojuzeRAlp5QAA=' width='101' height='67'></body></html>");
    let (url, server) = serve(html);
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let mut decoded = None;
    let end = Instant::now() + Duration::from_secs(10);
    while decoded.is_none() && Instant::now() < end {
        decoded = engine.surfaces().images(TAB).filter(|images| !images.is_empty());
        std::thread::sleep(Duration::from_millis(50));
    }
    let decoded = decoded.expect("the page's images are decoded");
    let key = decoded.keys().find(|key| key.starts_with("data:image/webp")).expect("the lossy webp image is decoded");
    assert!(matches!(decoded.get(key).map(AsRef::as_ref), Some(super::super::PageImage::Raster(_))));
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
#[ignore]
fn live_webp_gallery_image_formats() {
    report_page_images("https://developers.google.com/speed/webp/gallery1");
}

#[test]
#[ignore]
fn live_gstatic_webp_gallery_images() {
    let html = "<html><body style='margin:0'>\
        <img src='https://www.gstatic.com/webp/gallery/1.sm.webp' width='200'>\
        <img src='https://www.gstatic.com/webp/gallery/2.sm.webp' width='200'>\
        <img src='https://www.gstatic.com/webp/gallery/3.sm.webp' width='200'>\
        <img src='https://www.gstatic.com/webp/gallery/4.sm.webp' width='200'>\
        </body></html>";
    let (url, server) = serve(html.into());
    let _ = rustls::crypto::ring::default_provider().install_default();
    let (mut engine, events) = rig();
    resize(&mut engine, 1000);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let end = Instant::now() + Duration::from_secs(60);
    let mut decoded = None;
    while decoded.is_none() && Instant::now() < end {
        decoded = engine.surfaces().images(TAB).filter(|images| !images.is_empty());
        std::thread::sleep(Duration::from_millis(100));
    }
    let decoded = decoded.unwrap_or_default();
    let frame = engine.surfaces().frame(TAB).expect("frame");
    let mut total = 0;
    for item in frame.items() {
        if let celeris::rendering::DisplayItem::Image { url, data, .. } = item {
            total += 1;
            eprintln!("IMG decoded={} bytes={:?} {url}", decoded.contains_key(url), data.as_ref().map(|d| d.len()));
        }
    }
    eprintln!("GALLERY items={total} decoded={}", decoded.len());
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// The point a little into the first text run whose content has `needle`, and its font size.
fn point_in_text(engine: &CelerisEngine, needle: &str) -> (f32, f32, f32) {
    engine
        .surfaces()
        .frame(TAB)
        .unwrap()
        .items()
        .iter()
        .find_map(|item| match item {
            celeris::rendering::DisplayItem::Text { content, x, y, style, .. } if content.contains(needle) => {
                Some((*x, *y - style.size * 0.1, style.size))
            }
            _ => None,
        })
        .expect("the text is in the frame")
}

/// Presses Ctrl+C in the page and returns the text the page put on the clipboard.
fn copy_selection(engine: &mut CelerisEngine, events: &EventQueue) -> Option<String> {
    let ctrl = KeyModifiers { ctrl: true, ..KeyModifiers::default() };
    engine.handle(EngineCommand::PageKey { tab: TAB, key: "c".into(), code: "KeyC".into(), modifiers: ctrl, pressed: true });
    let mut copied = None;
    let end = Instant::now() + Duration::from_millis(800);
    while copied.is_none() && Instant::now() < end {
        while let Some(event) = events.try_recv() {
            if let EngineEvent::PageCopied { text, .. } = event {
                copied = Some(text);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    copied
}

#[test]
fn a_drag_across_text_selects_it_for_copy() {
    let (url, server) = serve("<html><body style='margin:0'><p style='font:20px sans-serif'>hello world</p></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y, _) = point_in_text(&engine, "hello");
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x: x + 1.0, y, button: 0, clicks: 1 });
    engine.handle(EngineCommand::PagePointerMove { tab: TAB, x: x + 100.0, y });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x: x + 100.0, y, button: 0 });
    let copied = copy_selection(&mut engine, &events).expect("ctrl+c copies");
    assert!(copied.contains("hello") && copied.contains("wor"), "{copied:?}");
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_double_click_selects_a_word_for_copy() {
    let (url, server) = serve("<html><body style='margin:0'><p style='font:20px sans-serif'>hello world</p></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y, _) = point_in_text(&engine, "hello");
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x: x + 4.0, y, button: 0, clicks: 2 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x: x + 4.0, y, button: 0 });
    assert_eq!(copy_selection(&mut engine, &events).as_deref(), Some("hello"));
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn ctrl_v_asks_the_window_to_paste() {
    let (url, server) = serve("<html><body><input id='f' value='abc'></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let ctrl = KeyModifiers { ctrl: true, ..KeyModifiers::default() };
    engine.handle(EngineCommand::PageKey { tab: TAB, key: "v".into(), code: "KeyV".into(), modifiers: ctrl, pressed: true });
    match next_event(&events, |e| matches!(e, EngineEvent::PasteRequested { .. })) {
        EngineEvent::PasteRequested { tab } => assert_eq!(tab, TAB),
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_focused_field_publishes_a_caret_through_typing_and_composition() {
    let (url, server) = serve("<html><body style='margin:0'><input id='f' style='font:20px sans-serif;width:300px;border:0;padding:0' value=''></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let frame = engine.surfaces().frame(TAB).unwrap();
    let (x, y) = frame
        .items()
        .iter()
        .find_map(|item| match item {
            celeris::rendering::DisplayItem::Control { x, y, height, .. } => Some((x + 2.0, y + height / 2.0)),
            _ => None,
        })
        .expect("the text field is in the frame");
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 0, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 0 });
    let caret = |engine: &CelerisEngine| engine.surfaces().caret(TAB);
    wait(|| caret(&engine).is_some());
    let start = caret(&engine).unwrap();
    for ch in ["a", "b"] {
        for pressed in [true, false] {
            engine.handle(EngineCommand::PageKey { tab: TAB, key: ch.into(), code: format!("Key{}", ch.to_ascii_uppercase()), modifiers: KeyModifiers::default(), pressed });
        }
    }
    wait(|| caret(&engine).is_some_and(|c| c[0] > start[0] + 1.0));
    engine.handle(EngineCommand::PageComposition { tab: TAB, composition: Composition::Start });
    engine.handle(EngineCommand::PageComposition { tab: TAB, composition: Composition::Update("한".into()) });
    wait(|| caret(&engine).is_some_and(|c| c[3] > 0.0));
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_click_on_a_select_asks_for_its_popup_and_a_choice_sets_it() {
    let (url, server) = serve(
        "<html><body style='margin:0'><select id='s' style='font:20px sans-serif'><option>apple</option><option>banana</option><option>cherry</option></select></body></html>".into(),
    );
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y) = engine
        .surfaces()
        .frame(TAB)
        .unwrap()
        .items()
        .iter()
        .find_map(|item| match item {
            celeris::rendering::DisplayItem::Control { x, y, width, height, .. } => Some((x + width / 2.0, y + height / 2.0)),
            _ => None,
        })
        .expect("the select is in the frame");
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 0, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 0 });
    match next_event(&events, |e| matches!(e, EngineEvent::SelectPopup { .. })) {
        EngineEvent::SelectPopup { options, selected, .. } => {
            let labels: Vec<&str> = options.iter().map(|o| o.label.as_str()).collect();
            assert_eq!(labels, vec!["apple", "banana", "cherry"]);
            assert_eq!(selected, 0);
        }
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::PageSelectChoose { tab: TAB, index: 2 });
    wait(|| {
        engine.surfaces().frame(TAB).is_some_and(|frame| {
            frame.items().iter().any(|item| matches!(item, celeris::rendering::DisplayItem::Text { content, .. } if content == "cherry"))
        })
    });
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_secondary_click_in_a_text_field_reports_the_field_for_the_menu() {
    let (url, server) = serve("<html><body style='margin:0'><input value='abc' style='display:block;margin:0;width:200px;height:30px'></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y) = (20.0, 15.0);
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 2, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 2 });
    engine.handle(EngineCommand::PageContextMenu { tab: TAB, x, y });
    match next_event(&events, |e| matches!(e, EngineEvent::ContextMenu { .. })) {
        EngineEvent::ContextMenu { field, selection, .. } => {
            assert!(field, "the field under the pointer is reported");
            assert!(selection.is_empty(), "a field's selection is not page text");
        }
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

#[test]
fn a_secondary_click_on_selected_page_text_reports_the_selection() {
    let (url, server) = serve("<html><body style='margin:0'><p style='margin:0;font-size:20px'>hello world</p></body></html>".into());
    let (mut engine, events) = rig();
    resize(&mut engine, 400);
    navigate(&mut engine, 1, url);
    finished(&events, 1);
    server.join().unwrap();
    let (x, y) = (12.0, 12.0);
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 0, clicks: 2 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 0 });
    engine.handle(EngineCommand::PagePointerDown { tab: TAB, x, y, button: 2, clicks: 1 });
    engine.handle(EngineCommand::PagePointerUp { tab: TAB, x, y, button: 2 });
    engine.handle(EngineCommand::PageContextMenu { tab: TAB, x, y });
    match next_event(&events, |e| matches!(e, EngineEvent::ContextMenu { .. })) {
        EngineEvent::ContextMenu { field, selection, .. } => {
            assert!(!field);
            assert_eq!(selection, "hello");
        }
        _ => unreachable!(),
    }
    engine.handle(EngineCommand::CloseView { tab: TAB });
}

/// Times a live page: when it shows, when it is loaded, and how long typed letters take to show.
/// Needs the network. Run with `--ignored --nocapture`, the address in `RUNE_TYPE_URL`.
#[test]
#[ignore]
fn live_typing_times() {
    use celeris::rendering::{ControlKind, DisplayItem};
    let _ = rustls::crypto::ring::default_provider().install_default();
    struct Print;
    impl log::Log for Print {
        fn enabled(&self, _: &log::Metadata) -> bool {
            true
        }
        fn log(&self, record: &log::Record) {
            eprintln!("[{}] {} -- {}", record.level(), record.target(), record.args().to_string().chars().take(400).collect::<String>());
        }
        fn flush(&self) {}
    }
    let _ = log::set_logger(&Print).map(|()| log::set_max_level(log::LevelFilter::Info));
    let url = std::env::var("RUNE_TYPE_URL").unwrap_or_else(|_| "https://www.youtube.com/".into());
    let (mut engine, events) = rig();
    engine.handle(EngineCommand::Resize { tab: TAB, x: 0, y: 0, width: 1280, height: 800 });
    let start = std::time::Instant::now();
    navigate(&mut engine, 1, url);
    let field = |engine: &CelerisEngine| {
        engine.surfaces().frame(TAB).and_then(|frame| {
            frame.items().iter().find_map(|item| match item {
                DisplayItem::Control { kind: ControlKind::Text | ControlKind::TextArea, value, x, y, width, height, .. } if *width > 40.0 => {
                    Some((value.clone(), x + width / 2.0, y + height / 2.0))
                }
                _ => None,
            })
        })
    };
    let (mut shown, mut loaded, mut typed) = (false, false, String::new());
    let mut sent: Option<std::time::Instant> = None;
    let mut waits = Vec::new();
    let mut next = start;
    while start.elapsed() < std::time::Duration::from_secs(30) && typed.len() < 24 {
        while let Some(event) = events.try_recv() {
            match event {
                EngineEvent::NavigationCommitted { .. } if !shown => {
                    shown = true;
                    eprintln!("shown at {:.2} s", start.elapsed().as_secs_f32());
                }
                EngineEvent::NavigationFinished { .. } if !loaded => {
                    loaded = true;
                    eprintln!("loaded at {:.2} s", start.elapsed().as_secs_f32());
                }
                EngineEvent::Console { level, message, .. } => eprintln!("console {level}: {}", message.chars().take(300).collect::<String>()),
                _ => {}
            }
        }
        if let Some((value, x, y)) = field(&engine) {
            if let Some(at) = sent.filter(|at| value.ends_with(&typed) || at.elapsed().as_secs() > 3) {
                waits.push(at.elapsed().as_millis());
                eprintln!("{:.2} s: \"{typed}\" after {} ms (field: {value})", start.elapsed().as_secs_f32(), at.elapsed().as_millis());
                sent = None;
                next = std::time::Instant::now() + std::time::Duration::from_millis(if loaded { 60 } else { 700 });
            }
            if sent.is_none() && std::time::Instant::now() >= next {
                if typed.is_empty() || std::env::var_os("RUNE_TYPE_CLICK").is_some() {
                    click_at(&mut engine, x, y);
                }
                let letter = char::from(b'a' + (typed.len() % 26) as u8);
                typed.push(letter);
                for pressed in [true, false] {
                    engine.handle(EngineCommand::PageKey { tab: TAB, key: letter.to_string(), code: format!("Key{}", letter.to_ascii_uppercase()), modifiers: KeyModifiers::default(), pressed });
                }
                sent = Some(std::time::Instant::now());
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    waits.sort_unstable();
    eprintln!("{} letters, middle {:?} ms, worst {:?} ms", waits.len(), waits.get(waits.len() / 2), waits.last());
    engine.handle(EngineCommand::CloseView { tab: TAB });
}
