use super::super::CelerisEngine;
use super::*;
use crate::engine::{Engine, EngineCommand, EventQueue, event_queue};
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
