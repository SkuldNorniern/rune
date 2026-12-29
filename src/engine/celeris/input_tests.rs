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
        rig.engine.handle(EngineCommand::Navigate { tab: rig.tab, generation: 1, url, post: None });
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
    pub fn settle(&mut self) -> Vec<EngineEvent> {
        let mut seen = Vec::new();
        let end = Instant::now() + Duration::from_millis(80);
        while Instant::now() < end {
            seen.extend(std::iter::from_fn(|| self.events.try_recv()));
            std::thread::sleep(Duration::from_millis(2));
        }
        seen.extend(std::iter::from_fn(|| self.events.try_recv()));
        seen
    }

    /// Sends a command and returns the events it caused.
    pub fn send(&mut self, command: EngineCommand) -> Vec<EngineEvent> {
        self.engine.handle(command);
        self.settle()
    }

    /// A left click at (x, y): press and release.
    pub fn click(&mut self, x: f32, y: f32) -> Vec<EngineEvent> {
        let tab = self.tab;
        self.send(EngineCommand::PagePointerDown { tab, x, y, button: 0, clicks: 1 });
        let mut events = self.send(EngineCommand::PagePointerUp { tab, x, y, button: 0 });
        events.extend(self.settle());
        events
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

/// A link block at the top left, 40 px high.
fn link_page(href: &str, target: &str) -> String {
    tall_page(&format!("<a id='l' href='{href}' target='{target}' style='display:block;height:40px;width:200px'>link</a>"))
}

fn navigations(events: &[EngineEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::PageNavigation { url, .. } => Some(url.clone()),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_click_on_a_link_follows_it() {
    let mut rig = Rig::new(&link_page("/next", ""));
    let events = rig.click(10.0, 10.0);
    let urls = navigations(&events);
    assert!(urls.iter().any(|u| u.ends_with("/next")), "the link navigates, got {urls:?}");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_link_with_target_blank_asks_for_a_new_tab() {
    let mut rig = Rig::new(&link_page("/blank", "_blank"));
    let events = rig.click(10.0, 10.0);
    let opened = events.iter().any(|e| matches!(e, EngineEvent::OpenTabRequested { url, .. } if url.ends_with("/blank")));
    assert!(opened, "target=_blank opens a tab, got {:?}", navigations(&events));
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_middle_click_reports_the_press_for_a_background_tab() {
    let mut rig = Rig::new(&link_page("/next", ""));
    let tab = rig.tab;
    let events = rig.send(EngineCommand::PagePointerDown { tab, x: 10.0, y: 10.0, button: 1, clicks: 1 });
    assert!(events.iter().any(|e| matches!(e, EngineEvent::MiddlePressed { prevented: false, .. })));
    rig.send(EngineCommand::PagePointerUp { tab, x: 10.0, y: 10.0, button: 1 });
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_drag_that_starts_on_a_link_is_not_a_click() {
    let mut rig = Rig::new(&link_page("/next", ""));
    let tab = rig.tab;
    rig.send(EngineCommand::PagePointerDown { tab, x: 10.0, y: 10.0, button: 0, clicks: 1 });
    rig.send(EngineCommand::PagePointerMove { tab, x: 120.0, y: 300.0 });
    let events = rig.send(EngineCommand::PagePointerUp { tab, x: 120.0, y: 300.0, button: 0 });
    assert!(navigations(&events).is_empty(), "a drag does not follow the link");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn an_in_page_anchor_moves_without_loading() {
    let mut rig = Rig::new(&link_page("#sec", ""));
    let events = rig.click(10.0, 10.0);
    assert!(navigations(&events).is_empty(), "the page is not loaded again");
    assert!(events.iter().any(|e| matches!(e, EngineEvent::PageUrlChanged { url, .. } if url.ends_with("#sec"))), "the anchor is followed in place, got {events:?}");
}

/// A page whose handlers report what happened by setting the title.
fn controls_page(body: &str) -> String {
    tall_page(&format!("<script>function report(t){{ location.href = '/' + t; }}</script>{body}"))
}

/// What the page reported: `report(name)` navigates to `/name`, so the name is the last path part.
fn titles(events: &[EngineEvent]) -> Vec<String> {
    navigations(events)
        .iter()
        .filter_map(|u| u.rsplit('/').next().map(str::to_string))
        .collect()
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_click_on_a_child_of_a_button_clicks_the_button() {
    let mut rig = Rig::new(&controls_page(
        "<button onclick=\"report('hit')\" style='display:block;width:200px;height:40px;padding:0;border:0'><span style='display:block;height:30px'>go</span></button>",
    ));
    let events = rig.click(10.0, 10.0);
    assert!(titles(&events).iter().any(|t| t == "hit"), "the span's click reaches the button");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_label_toggles_its_checkbox_and_a_disabled_button_does_nothing() {
    let mut rig = Rig::new(&controls_page(
        "<label for='c' style='display:block;height:30px'>Name</label>\
         <input id='c' type='checkbox' onchange=\"report('checked')\" style='display:block;width:20px;height:20px'>\
         <button disabled onclick=\"report('disabled-fired')\" style='display:block;width:100px;height:30px'>no</button>",
    ));
    let events = rig.click(10.0, 10.0);
    assert!(titles(&events).iter().any(|t| t == "checked"), "clicking the label checks its box");
    let events = rig.click(10.0, 60.0);
    assert!(!titles(&events).iter().any(|t| t == "disabled-fired"), "a disabled button takes no click");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn space_and_enter_on_a_focused_button_click_it() {
    let mut rig = Rig::new(&controls_page(
        "<button id='b' onclick=\"report('key')\" style='display:block;width:100px;height:30px'>b</button>",
    ));
    let tab = rig.tab;
    rig.click(10.0, 10.0);
    rig.send(EngineCommand::PageKey { tab, key: " ".into(), code: "Space".into(), modifiers: Default::default(), pressed: true });
    let released = rig.send(EngineCommand::PageKey { tab, key: " ".into(), code: "Space".into(), modifiers: Default::default(), pressed: false });
    assert!(titles(&released).iter().any(|t| t == "key"), "Space on a focused button clicks it when released");
    let pressed = rig.send(EngineCommand::PageKey { tab, key: "Enter".into(), code: "Enter".into(), modifiers: Default::default(), pressed: true });
    assert!(titles(&pressed).iter().any(|t| t == "key"), "Enter on a focused button clicks it");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn enter_in_a_field_submits_its_form() {
    let mut rig = Rig::new(&controls_page(
        "<form action='/submitted'><input id='q' name='q' style='display:block;width:200px;height:30px'></form>",
    ));
    let tab = rig.tab;
    rig.click(10.0, 10.0);
    let events = rig.send(EngineCommand::PageKey { tab, key: "Enter".into(), code: "Enter".into(), modifiers: Default::default(), pressed: true });
    assert!(navigations(&events).iter().any(|u| u.contains("/submitted")), "Enter submits, got {:?}", navigations(&events));
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_select_opens_a_popup_and_a_choice_changes_it() {
    let mut rig = Rig::new(&controls_page(
        "<select id='s' onchange=\"report('chose-' + this.value)\" style='display:block;width:200px;height:30px'><option value='a'>a</option><option value='b'>b</option></select>",
    ));
    let tab = rig.tab;
    let events = rig.click(10.0, 10.0);
    assert!(events.iter().any(|e| matches!(e, EngineEvent::SelectPopup { .. })), "the select asks for a popup");
    let events = rig.send(EngineCommand::PageSelectChoose { tab, index: 1 });
    assert!(titles(&events).iter().any(|t| t == "chose-b"), "choosing an option fires change");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_pointer_over_a_link_shows_a_hand() {
    let mut rig = Rig::new(&link_page("/next", ""));
    let tab = rig.tab;
    rig.send(EngineCommand::PagePointerMove { tab, x: 10.0, y: 10.0 });
    let cursor = rig.engine.surfaces().cursor(tab);
    assert_eq!(cursor.as_deref(), Some("pointer"), "a link shows the hand cursor");
}


/// A form with one text field at the top left, 300 px wide. Enter submits it, and the
/// submitted URL carries the field's value as `q`.
fn field_page(value: &str) -> String {
    tall_page(&format!(
        "<form action='/v'><input id='f' name='q' value='{value}' style='display:block;width:300px;height:30px'></form>"
    ))
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(byte) = u8::from_str_radix(&text[i + 1..i + 3], 16) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The value the field held when Enter submitted it.
fn submitted(events: &[EngineEvent]) -> Option<String> {
    navigations(events).into_iter().find(|u| u.contains("/v?")).map(|u| {
        let query = u.split_once('?').map(|(_, q)| q).unwrap_or("");
        let value = query.strip_prefix("q=").unwrap_or(query);
        percent_decode(&value.replace('+', " "))
    })
}

impl Rig {
    fn type_text(&mut self, text: &str) {
        let tab = self.tab;
        self.send(EngineCommand::PageText { tab, text: text.into() });
    }

    fn enter(&mut self) -> Vec<EngineEvent> {
        let tab = self.tab;
        self.send(EngineCommand::PageKey { tab, key: "Enter".into(), code: "Enter".into(), modifiers: Default::default(), pressed: true })
    }

    fn chord(&mut self, key: &str, code: &str, shift: bool) -> Vec<EngineEvent> {
        let tab = self.tab;
        let modifiers = KeyModifiers { ctrl: true, shift, ..Default::default() };
        self.send(EngineCommand::PageKey { tab, key: key.into(), code: code.into(), modifiers, pressed: true })
    }

    /// A press with `clicks` clicks in a row (2 for a double click).
    fn click_count(&mut self, x: f32, y: f32, clicks: u32) {
        let tab = self.tab;
        self.send(EngineCommand::PagePointerDown { tab, x, y, button: 0, clicks });
        self.send(EngineCommand::PagePointerUp { tab, x, y, button: 0 });
    }
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_click_puts_the_caret_where_it_lands() {
    let mut rig = Rig::new(&field_page("hello"));
    rig.click(280.0, 15.0);
    rig.type_text("!");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("hello!"), "a click past the end puts the caret at the end");
    let mut rig = Rig::new(&field_page("hello"));
    rig.click(3.0, 15.0);
    rig.type_text("X");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("Xhello"), "a click at the start puts the caret there");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_double_click_selects_a_word_and_a_triple_click_the_field() {
    let mut rig = Rig::new(&field_page("hello world"));
    rig.click_count(3.0, 15.0, 2);
    rig.type_text("Z");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("Z world"), "the double click selects the first word");
    let mut rig = Rig::new(&field_page("hello world"));
    rig.click_count(3.0, 15.0, 3);
    rig.type_text("Z");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("Z"), "the triple click selects all");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn ctrl_a_then_typing_replaces_the_field() {
    let mut rig = Rig::new(&field_page("hello"));
    rig.click(280.0, 15.0);
    rig.chord("a", "KeyA", false);
    rig.type_text("new");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("new"));
}


#[test]
#[ignore = "drives a real page; run with --ignored"]
fn korean_composition_commits_into_a_page_field() {
    use crate::engine::Composition;
    let mut rig = Rig::new(&field_page(""));
    rig.click(280.0, 15.0);
    let tab = rig.tab;
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Start });
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Update("하".into()) });
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Update("한".into()) });
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::End("한".into()) });
    rig.type_text("국");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("한국"), "the committed syllable and the next typed one both stay");
}

/// The text the page copied, from its copy event.
fn copied(events: &[EngineEvent]) -> Option<String> {
    events.iter().find_map(|e| match e {
        EngineEvent::PageCopied { text, .. } => Some(text.clone()),
        _ => None,
    })
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_drag_selects_text_and_ctrl_c_copies_it() {
    let mut rig = Rig::new(&tall_page("<p style='font-size:20px;margin:0'>hello world</p>"));
    let tab = rig.tab;
    rig.send(EngineCommand::PagePointerDown { tab, x: 1.0, y: 10.0, button: 0, clicks: 1 });
    rig.send(EngineCommand::PagePointerMove { tab, x: 400.0, y: 10.0 });
    rig.send(EngineCommand::PagePointerUp { tab, x: 400.0, y: 10.0, button: 0 });
    let events = rig.chord("c", "KeyC", false);
    let text = copied(&events).expect("Ctrl+C copies the selection");
    assert!(text.contains("hello world"), "the dragged text is copied, got {text:?}");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn ctrl_a_then_copy_keeps_the_line_breaks() {
    let mut rig = Rig::new(&tall_page("<p style='margin:0'>first</p><p style='margin:0'>second</p>"));
    rig.chord("a", "KeyA", false);
    let events = rig.chord("c", "KeyC", false);
    let text = copied(&events).expect("Ctrl+C copies the page selection");
    assert!(text.contains("first") && text.contains("second"), "got {text:?}");
    assert!(text.contains('\n'), "the two paragraphs keep a line break between them, got {text:?}");
}

/// A heavy page for the lag probe: a field, a clock a timer updates (when busy), and 2000 rows with listeners.
fn heavy_page(busy: bool) -> String {
    let rows: String = (0..2000).map(|i| format!("<div class='c'><span>item {i}</span></div>")).collect();
    let interval = if busy { 16 } else { 3_600_000 };
    format!(
        "<html><head><style>body{{margin:0;font:14px sans-serif}} #f{{display:block;height:30px;width:300px}} \
         #clock{{height:20px}} .c{{height:30px;box-sizing:border-box;border-bottom:1px solid #ddd}} .c:hover{{background:#eef}}\
         </style></head><body><input id='f'><div id='clock'>0</div>{rows}<script>\
         var rows = document.querySelectorAll('.c');\
         for (var i = 0; i < rows.length; i++) {{ rows[i].addEventListener('mousemove', function(){{}}); \
           rows[i].addEventListener('click', function(){{}}); rows[i].addEventListener('wheel', function(){{}}); }}\
         document.addEventListener('mousemove', function(){{}}); document.addEventListener('keydown', function(){{}});\
         document.addEventListener('input', function(){{}});\
         var n = 0; setInterval(function(){{ document.getElementById('clock').textContent = 'tick ' + (n++); }}, {interval});\
         </script></body></html>"
    )
}

/// Sends `commands` and waits until the page has handled them: a context menu request is answered
/// with an event and never repaints, so its answer comes after everything sent before it.
/// Returns the time to that answer and how many frames arrived meanwhile.
fn lag_sample(rig: &mut Rig, commands: Vec<EngineCommand>) -> (Duration, usize) {
    let tab = rig.tab;
    let start = Instant::now();
    for command in commands {
        rig.engine.handle(command);
    }
    rig.engine.handle(EngineCommand::PageContextMenu { tab, x: 0.0, y: 0.0 });
    let end = Instant::now() + Duration::from_secs(20);
    let mut frames = 0;
    loop {
        while let Some(event) = rig.events.try_recv() {
            match event {
                EngineEvent::FrameReady { .. } => frames += 1,
                EngineEvent::ContextMenu { .. } => return (start.elapsed(), frames),
                _ => {}
            }
        }
        assert!(Instant::now() < end, "the page never answered");
        std::hint::spin_loop();
    }
}

fn lag_row_y(i: usize) -> f32 {
    65.0 + 30.0 * (i % 60) as f32
}

/// Timing probe: each kind of input on a heavy page, idle and busy. Run in a release build:
/// `cargo test --release --lib lag_probe -- --ignored --nocapture`.
#[test]
#[ignore = "timing probe; run in release with --ignored --nocapture"]
fn lag_probe() {
    let tab = TabId::new(TAB);
    type Make = fn(usize, TabId) -> Vec<EngineCommand>;
    let kinds: [(&str, Make); 7] = [
        ("baseline (ack only)", |_, _| Vec::new()),
        ("move, hover changes", |i, tab| {
            let y = if i % 2 == 0 { 65.0 } else { 95.0 };
            vec![EngineCommand::PagePointerMove { tab, x: 100.0, y }]
        }),
        ("move, same element", |i, tab| {
            let d = (i % 2) as f32;
            vec![EngineCommand::PagePointerMove { tab, x: 100.0 + d, y: 65.0 + d }]
        }),
        ("wheel", |i, tab| {
            let dy = if i % 2 == 0 { 40.0 } else { -40.0 };
            vec![EngineCommand::PageWheel { tab, x: 300.0, y: 300.0, dy }]
        }),
        ("click (down + up)", |i, tab| {
            let y = lag_row_y(i);
            vec![
                EngineCommand::PagePointerDown { tab, x: 5.0, y, button: 0, clicks: 1 },
                EngineCommand::PagePointerUp { tab, x: 5.0, y, button: 0 },
            ]
        }),
        ("key ArrowDown/Up", |i, tab| {
            let key = if i % 2 == 0 { "ArrowDown" } else { "ArrowUp" };
            vec![EngineCommand::PageKey { tab, key: key.into(), code: key.into(), modifiers: Default::default(), pressed: true }]
        }),
        ("typing in a field", |_, tab| vec![EngineCommand::PageText { tab, text: "a".into() }]),
    ];
    for busy in [false, true] {
        let mut rig = Rig::new(&heavy_page(busy));
        let focus = rig.click(50.0, 15.0);
        let _ = focus;
        eprintln!("--- {} page: time from event to answer (ms), frames per event", if busy { "busy" } else { "idle" });
        for (name, make) in kinds {
            if name.starts_with("typing") {
                rig.click(50.0, 15.0);
            }
            let mut times = Vec::new();
            let mut frames = 0;
            for i in 0..60 {
                let (took, shown) = lag_sample(&mut rig, make(i, tab));
                times.push(took.as_secs_f64() * 1000.0);
                frames += shown;
            }
            let mut sorted = times.clone();
            sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let avg = times.iter().sum::<f64>() / times.len() as f64;
            eprintln!(
                "{name:<22} avg {avg:7.3}  median {:7.3}  worst {:7.3}  frames/event {:.2}",
                sorted[sorted.len() / 2],
                sorted[sorted.len() - 1],
                frames as f64 / 60.0
            );
        }
    }
}

/// The colour of the text run `text`, as the last frame drew it.
fn text_color(rig: &Rig, text: &str) -> Option<(u8, u8, u8, u8)> {
    let frame = rig.engine.surfaces().frame(rig.tab)?;
    frame.items().iter().find_map(|item| match item {
        celeris::rendering::DisplayItem::Text { content, color, .. } if content == text => Some(color.rgba()),
        _ => None,
    })
}

/// The vertical position of the text run `text` in the last frame.
fn text_y(rig: &Rig, text: &str) -> Option<f32> {
    let frame = rig.engine.surfaces().frame(rig.tab)?;
    frame.items().iter().find_map(|item| match item {
        celeris::rendering::DisplayItem::Text { content, y, .. } if content == text => Some(*y),
        _ => None,
    })
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn hover_and_active_restyle_a_link_until_the_pointer_leaves() {
    let html = tall_page("<style>a{color:rgb(0,0,255)} a:hover{color:rgb(255,0,0)} a:active{color:rgb(255,255,0)}</style><a id='l' href='/h' style='display:block;height:40px;width:200px'>link</a>");
    let mut rig = Rig::new(&html);
    assert_eq!(text_color(&rig, "link"), Some((0, 0, 255, 255)), "the link starts blue");
    let tab = rig.tab;
    rig.send(EngineCommand::PagePointerMove { tab, x: 10.0, y: 10.0 });
    assert_eq!(text_color(&rig, "link"), Some((255, 0, 0, 255)), "the pointer over it makes it red");
    rig.send(EngineCommand::PagePointerDown { tab, x: 10.0, y: 10.0, button: 0, clicks: 1 });
    assert_eq!(text_color(&rig, "link"), Some((255, 255, 0, 255)), "a press makes it yellow");
    rig.send(EngineCommand::PagePointerMove { tab, x: 500.0, y: 300.0 });
    rig.send(EngineCommand::PagePointerUp { tab, x: 500.0, y: 300.0, button: 0 });
    assert_eq!(text_color(&rig, "link"), Some((0, 0, 255, 255)), "away from it, it is blue again");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn focus_styles_a_field_while_it_has_the_focus() {
    let html = tall_page("<style>div:focus{background:rgb(0,255,0)}</style><div id='f' tabindex='0' style='height:30px;width:200px'>focus me</div>");
    let mut rig = Rig::new(&html);
    let green = |rig: &Rig| {
        rig.engine.surfaces().frame(rig.tab).is_some_and(|frame| {
            frame.items().iter().any(|item| matches!(item, celeris::rendering::DisplayItem::Rectangle { color, .. } if color.rgba() == (0, 255, 0, 255)))
        })
    };
    assert!(!green(&rig), "an unfocused field is not green");
    rig.click(20.0, 10.0);
    assert!(green(&rig), "the focused field takes its :focus style");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn links_around_blocks_images_and_spans_all_follow() {
    let mut rig = Rig::new(&tall_page("<a href='/blk'><div style='height:40px;width:200px'>block</div></a>"));
    assert!(navigations(&rig.click(10.0, 10.0)).iter().any(|u| u.ends_with("/blk")), "a link around a block follows");
    let mut rig = Rig::new(&tall_page("<a href='/img'><img src='/pic.png' width='40' height='40' style='display:block'></a>"));
    assert!(navigations(&rig.click(10.0, 10.0)).iter().any(|u| u.ends_with("/img")), "a link around an image follows");
    let mut rig = Rig::new(&tall_page("<p style='margin:0'><a href='/sp'><span>span text</span></a></p>"));
    assert!(navigations(&rig.click(5.0, 8.0)).iter().any(|u| u.ends_with("/sp")), "a link around a span follows");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn a_wheel_over_a_nested_scroll_area_moves_that_area_not_the_page() {
    let html = tall_page("<div id='box' style='height:100px;width:200px;overflow:auto'><div style='height:1000px'><p style='margin:0'>inner</p></div></div>");
    let mut rig = Rig::new(&html);
    let before = text_y(&rig, "inner").expect("the inner text is drawn");
    let tab = rig.tab;
    rig.send(EngineCommand::PageWheel { tab, x: 50.0, y: 50.0, dy: 60.0 });
    assert_eq!(rig.scroll(), 0.0, "the page itself does not move");
    let after = text_y(&rig, "inner").expect("the inner text is still drawn");
    assert!(after < before, "the inner area scrolled: {before} -> {after}");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn match_media_follows_the_dark_pages_flag_live() {
    let html = controls_page("<button id='b' onclick=\"report(matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light')\">x</button>");
    let mut rig = Rig::new(&html);
    let tab = rig.tab;
    rig.send(EngineCommand::PagePrefersDark { dark: true });
    assert_eq!(titles(&rig.click(10.0, 10.0)).last().map(String::as_str), Some("dark"), "a dark page matches the dark query");
    rig.send(EngineCommand::PagePrefersDark { dark: false });
    assert_eq!(titles(&rig.click(10.0, 10.0)).last().map(String::as_str), Some("light"), "a light page does not");
    let _ = tab;
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn enter_while_composing_ends_the_composition_without_submitting() {
    use crate::engine::Composition;
    let mut rig = Rig::new(&field_page("ab"));
    rig.click(280.0, 15.0);
    rig.type_text("c");
    let tab = rig.tab;
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Start });
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Update("한".into()) });
    let first = rig.enter();
    assert!(submitted(&first).is_none(), "Enter in a composition does not submit");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("abc한"), "the committed text is kept and a later Enter submits");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn backspace_and_arrows_edit_a_page_field_after_composition() {
    let mut rig = Rig::new(&field_page("abc"));
    rig.click(280.0, 15.0);
    rig.key("Backspace", "Backspace", false);
    rig.key("ArrowLeft", "ArrowLeft", false);
    rig.type_text("X");
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("aXb"), "Backspace drops the last character, ArrowLeft moves the caret before it");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn blur_while_composing_commits_the_text() {
    use crate::engine::Composition;
    let mut rig = Rig::new(&field_page("abc"));
    rig.click(280.0, 15.0);
    let tab = rig.tab;
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Start });
    rig.send(EngineCommand::PageComposition { tab, composition: Composition::Update("가".into()) });
    rig.click(280.0, 400.0);
    rig.click(280.0, 15.0);
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("abc가"), "leaving the field commits what was composing");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn ctrl_z_and_redo_step_back_through_page_field_edits() {
    let mut rig = Rig::new(&field_page("abc"));
    rig.click(280.0, 15.0);
    rig.type_text("d");
    rig.chord("z", "KeyZ", false);
    rig.chord("z", "KeyZ", true);
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("abcd"), "undo then redo brings the typed text back");
    let mut rig = Rig::new(&field_page("abc"));
    rig.click(280.0, 15.0);
    rig.type_text("d");
    rig.chord("z", "KeyZ", false);
    assert_eq!(submitted(&rig.enter()).as_deref(), Some("abc"), "undo takes the typed run back");
}

#[test]
#[ignore = "drives a real page; run with --ignored"]
fn the_developer_tools_read_and_change_the_page() {
    use crate::engine::inspect::{InspectAsk, InspectReply, NodeEdit, RowKind};
    let mut rig = Rig::new("<body><p id='a' style='color:red'>hi</p><script>localStorage.setItem(\"it's\", '1')</script></body>");
    let tab = rig.tab;
    let replies = |rig: &mut Rig, ask| -> Vec<InspectReply> { rig.send(EngineCommand::Inspect { tab, ask }).into_iter().filter_map(|e| if let EngineEvent::Inspected { reply, .. } = e { Some(reply) } else { None }).collect() };
    replies(&mut rig, InspectAsk::Open(true));
    let found = replies(&mut rig, InspectAsk::Find("#a".into())).into_iter().find_map(|r| if let InspectReply::Found(nodes) = r { nodes.first().copied() } else { None });
    let node = found.expect("the paragraph is found");
    let tree = replies(&mut rig, InspectAsk::Tree(Default::default())).into_iter().find_map(|r| if let InspectReply::Tree(rows) = r { Some(rows) } else { None });
    assert!(matches!(&tree.expect("a tree")[0].kind, RowKind::Element { tag, .. } if tag == "html"));

    std::thread::sleep(Duration::from_millis(300));
    let events = replies(&mut rig, InspectAsk::Edit { node, edit: NodeEdit::Style("height".into(), "70px".into()) });
    let told = |events: &[InspectReply]| events.iter().any(|r| matches!(r, InspectReply::Changed { page: true, .. }));
    let mut changed = told(&events);
    for _ in 0..10 {
        changed |= told(&rig.settle().into_iter().filter_map(|e| if let EngineEvent::Inspected { reply, .. } = e { Some(reply) } else { None }).collect::<Vec<_>>());
    }
    assert!(changed, "a change of the page is told");
    let facts = replies(&mut rig, InspectAsk::Node(node)).into_iter().find_map(|r| if let InspectReply::Node(facts) = r { facts } else { None }).expect("the paragraph's facts");
    assert_eq!(facts.area.expect("a box")[3], 70.0);

    let events = rig.send(EngineCommand::Inspect { tab, ask: InspectAsk::Run { source: "$0.id + 1".into(), node: Some(node) } });
    assert!(events.iter().any(|e| matches!(e, EngineEvent::Console { level, message, .. } if level == "result" && message.contains("a1"))), "{events:?}");

    let local = |rig: &mut Rig| replies(rig, InspectAsk::Storage).into_iter().find_map(|r| if let InspectReply::Storage(facts) = r { Some(facts.local) } else { None }).expect("the storage");
    assert_eq!(local(&mut rig), [("it's".to_string(), "1".to_string())]);
    replies(&mut rig, InspectAsk::RemoveItem { key: "it's".into(), session: false });
    assert!(local(&mut rig).is_empty());
}
