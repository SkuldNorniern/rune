//! Offscreen pictures of the whole window, with fixed sample data.
//!
//! `cargo test --lib ui::shots -- --ignored` writes PNGs to `D:/tmp/rune-ui/`
//! (or `RUNE_SHOT_DIR`), named `<prefix><theme>-<lang>-<width>x<height>.png` plus
//! the scenario pictures. `RUNE_SHOT_PREFIX` puts a prefix on every name.

use std::path::PathBuf;

use aurea::render::{CpuRasterizer, Renderer, SurfaceInfo};

use crate::storage::settings::ThemeChoice;
use super::find::{Find, Match};
use super::lang::Lang;
use super::text_input::TextInput;
use super::view;
use super::Shell;
use crate::app::Command;
use crate::browser::session::{Session, TabRecord, WorkspaceRecord};
use crate::browser::{DEFAULT_PROFILE, Favicon};
use crate::engine::fake::FakeLog;
use crate::engine::{EngineCommand, EngineEvent};

const WINDOW: (u32, u32) = (1280, 820);
const NARROW: (u32, u32) = (760, 600);

/// Sample tabs of the first workspace: url and title.
fn sample_tabs() -> Vec<TabRecord> {
    let named: [(&str, &str); 8] = [
        ("https://www.rust-lang.org/", "Rust Programming Language"),
        ("https://github.com/SkuldNorniern/aurea", "GitHub - SkuldNorniern/aurea: Native UI toolkit"),
        ("https://news.naver.com/", "네이버 뉴스 - 오늘의 주요 기사와 날씨 정보"),
        ("https://example.com/long", "An extremely long page title that keeps going well past the sidebar edge"),
        ("https://www.youtube.com/watch?v=sample", "Rune UI notes, drafted in one sitting"),
        ("https://docs.rs/aurea", "aurea - Rust"),
        ("https://example.org/", "Example Domain"),
        ("https://ko.wikipedia.org/wiki/브라우저", "브라우저 - 위키백과, 우리 모두의 백과사전"),
    ];
    let mut tabs: Vec<TabRecord> = named
        .iter()
        .map(|(url, title)| TabRecord { url: url.to_string(), title: title.to_string(), pinned: false })
        .collect();
    for n in tabs.len()..30 {
        tabs.push(TabRecord {
            url: format!("https://site{n}.example/page"),
            title: format!("Article number {n} about the weather"),
            pinned: false,
        });
    }
    tabs
}

fn sample_session() -> Session {
    let small = |tabs: usize, name: &str| WorkspaceRecord {
        name: name.to_string(),
        profile: Some(DEFAULT_PROFILE),
        tabs: (0..tabs)
            .map(|i| TabRecord { url: format!("https://ws{i}.example/"), title: format!("Tab {i}"), pinned: false })
            .collect(),
        selected: Some(0),
    };
    Session {
        workspaces: vec![
            WorkspaceRecord {
                name: "Research".to_string(),
                profile: Some(DEFAULT_PROFILE),
                tabs: sample_tabs(),
                selected: Some(4),
            },
            small(2, ""),
            small(1, "쇼핑"),
        ],
        current: 0,
    }
}

/// A 32-pixel icon: a disc of `rgb` on a transparent square.
fn disc(rgb: [u8; 3]) -> Favicon {
    let side = 32u32;
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for y in 0..side {
        for x in 0..side {
            let (dx, dy) = (x as f32 + 0.5 - 16.0, y as f32 + 0.5 - 16.0);
            let inside = dx * dx + dy * dy <= 13.0 * 13.0;
            rgba.extend_from_slice(&[rgb[0], rgb[1], rgb[2], if inside { 255 } else { 0 }]);
        }
    }
    Favicon::new(side, side, rgba).expect("the icon fits")
}

/// A window with the sample data, animations settled, one finished download,
/// and the selected tab loading.
pub(super) fn sample(lang: Lang, appearance: ThemeChoice) -> (Shell, FakeLog) {
    let (mut shell, log) = Shell::for_test(sample_session(), lang);
    shell.anim.set_instant(true);
    shell.registry.borrow_mut().change_settings(|s| s.theme = appearance);
    // Varied icons: colourful, dark, light, and none (the letter tile).
    let sites: [(&str, Option<[u8; 3]>); 6] = [
        ("https://www.rust-lang.org/", Some([222, 110, 60])),
        ("https://github.com/SkuldNorniern/aurea", Some([24, 24, 27])),
        ("https://news.naver.com/", Some([30, 180, 90])),
        ("https://www.youtube.com/watch?v=sample", Some([230, 40, 40])),
        ("https://docs.rs/aurea", Some([236, 238, 242])),
        ("https://example.org/", None),
    ];
    for (url, colour) in sites {
        if let Some(rgb) = colour {
            shell.icons.put(Some(DEFAULT_PROFILE), url, disc(rgb));
        }
    }
    for (url, title, visits) in [
        ("https://www.rust-lang.org/", "Rust Programming Language", 5),
        ("https://github.com/SkuldNorniern/aurea", "GitHub - SkuldNorniern/aurea", 4),
        ("https://news.naver.com/", "네이버 뉴스", 3),
        ("https://www.youtube.com/watch?v=sample", "Rune UI notes", 2),
        ("https://docs.rs/aurea", "aurea - Rust", 2),
    ] {
        for _ in 0..visits {
            shell.history.record(Some(DEFAULT_PROFILE), url, title);
        }
    }
    let url = "https://example.com/files/annual-report-2026.pdf".to_string();
    shell.downloads.started(url.clone(), PathBuf::from("D:/Downloads/annual-report-2026.pdf"));
    shell.downloads.finished(url, Some(PathBuf::from("D:/Downloads/annual-report-2026.pdf")), true);
    (shell, log)
}

/// Draws the whole window at `size` and returns its pixels as RGBA.
pub(super) fn render(shell: &mut Shell, size: (u32, u32)) -> Vec<u8> {
    let mut raster = CpuRasterizer::with_size(size);
    {
        let mut ctx = raster.begin_frame().expect("a frame");
        view::draw(ctx.as_mut(), shell).expect("the window draws");
    }
    raster.end_frame().expect("the frame ends");
    raster
        .pixels()
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
        .collect()
}

fn write_png(dir: &std::path::Path, name: &str, size: (u32, u32), rgba: Vec<u8>) {
    let png = aurea_image::encode_png(&aurea_image::Image::new((size.0, size.1), rgba)).expect("the picture encodes");
    std::fs::write(dir.join(name), png).expect("the picture is written");
}

/// The window drawn by the GPU, against the CPU's picture: what differs, and how long each took.
#[test]
#[ignore = "Needs a GPU"]
fn the_gpu_draws_the_window_as_the_cpu_does() {
    use aurea::render::{BlendSpace, Surface, ZenGpuContext, ZenGpuRenderer};
    use std::time::Instant;
    let context = std::sync::Arc::new(ZenGpuContext::new().expect("a GPU opens"));
    eprintln!("gpu: {}", context.info().name);
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let bytes = |words: &[u32]| words.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect::<Vec<u8>>();
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        let mut cpu = CpuRasterizer::with_size(WINDOW);
        cpu.set_blend_space(BlendSpace::Srgb);
        cpu.init(Surface::Cpu, SurfaceInfo::with_size(WINDOW, 1.0)).expect("the CPU starts");
        let mut gpu = ZenGpuRenderer::offscreen(std::sync::Arc::clone(&context), WINDOW, 1.0).expect("the GPU starts");
        gpu.set_blend_space(BlendSpace::Srgb);
        // The first frame fills the glyph and picture caches.
        for turn in 0..3 {
            let (mut shell, _log) = sample(Lang::En, appearance);
            let began = Instant::now();
            view::draw(cpu.begin_frame().expect("a frame").as_mut(), &mut shell).expect("the window draws");
            cpu.end_frame().expect("the frame ends");
            let on_cpu = began.elapsed();
            let (mut shell, _log) = sample(Lang::En, appearance);
            let began = Instant::now();
            view::draw(gpu.begin_frame().expect("a frame").as_mut(), &mut shell).expect("the window draws");
            gpu.end_frame().expect("the frame ends");
            eprintln!("{theme} {turn}: cpu {on_cpu:?}, gpu {:?}, not on the gpu {:?}", began.elapsed(), gpu.last_frame_missing());
        }
        let want = cpu.frame_output().expect("the CPU's picture").words().to_vec();
        let got = gpu.frame_output().expect("the GPU's picture").words().to_vec();
        let apart = |g: u32, w: u32| [0, 8, 16].into_iter().map(|k| ((g >> k) & 255).abs_diff((w >> k) & 255)).max().unwrap_or(0);
        let far = got.iter().zip(&want).filter(|(g, w)| apart(**g, **w) > 24).count();
        eprintln!("{theme}: {far} of {} pixels differ by more than 24", want.len());
        write_png(&dir, &format!("gpu-{theme}.png"), WINDOW, bytes(&got));
        write_png(&dir, &format!("cpu-{theme}.png"), WINDOW, bytes(&want));
        assert!(far < want.len() / 500, "the pictures match");
    }
}

#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn window_pictures() {
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    let themes = [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")];

    for (appearance, theme) in themes {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for size in [WINDOW, NARROW] {
                let (mut shell, _log) = sample(lang, appearance);
                let rgba = render(&mut shell, size);
                write_png(&dir, &format!("{prefix}{theme}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
            }
        }
    }

    for (appearance, theme) in themes {
        let (mut shell, _log) = sample(Lang::En, appearance);
        shell.mouse = (120.0, 40.0);
        shell.open_profile_menu();
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-menu-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);

        let (mut shell, _log) = sample(Lang::En, appearance);
        shell.find = Some(Find {
            input: TextInput::start("rust"),
            current: 0,
            matches: vec![
                Match { x: 300.0, y: 180.0, width: 52.0, height: 18.0 },
                Match { x: 420.0, y: 260.0, width: 52.0, height: 18.0 },
            ],
        });
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-find-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);

        let (mut shell, _log) = sample(Lang::En, appearance);
        shell.command(Command::OpenTab { input: None });
        shell.editing = true;
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-newtab-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);

        let (mut shell, log) = sample(Lang::En, appearance);
        // The selected tab's load is the last navigation the engine heard of.
        let (tab, generation) = log
            .take()
            .into_iter()
            .rev()
            .find_map(|c| match c {
                EngineCommand::Navigate { tab, generation, .. } => Some((tab, generation)),
                _ => None,
            })
            .expect("the selected tab navigates");
        shell.controller.handle_event(EngineEvent::LoadFailed {
            tab,
            generation,
            message: "net::ERR_NAME_NOT_RESOLVED".to_string(),
        });
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-error-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);
    }
}

#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn scenario_pictures() {
    use super::view::{Hit, layout};
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    let themes = [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")];
    for (appearance, theme) in themes {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            // Suggestions open under the omnibox while typing.
            let (mut shell, _log) = sample(lang, appearance);
            shell.editing = true;
            shell.omnibox = TextInput::start("rust");
            let rgba = render(&mut shell, WINDOW);
            write_png(&dir, &format!("{prefix}{theme}-suggest-{tag}-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);

            // A new tab: large field, most visited tiles.
            let (mut shell, _log) = sample(lang, appearance);
            shell.command(Command::OpenTab { input: None });
            shell.editing = true;
            let rgba = render(&mut shell, WINDOW);
            write_png(&dir, &format!("{prefix}{theme}-newtab-{tag}-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);
            let rgba = render(&mut shell, NARROW);
            write_png(&dir, &format!("{prefix}{theme}-newtab-{tag}-{}x{}.png", NARROW.0, NARROW.1), NARROW, rgba);
        }

        // The sidebar menu, with icons on and off.
        let (mut shell, _log) = sample(Lang::En, appearance);
        shell.mouse = (60.0, 330.0);
        shell.open_sidebar_menu();
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-sidebar-menu-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);

        let (mut shell, _log) = sample(Lang::En, appearance);
        shell.registry.borrow_mut().change_settings(|s| s.show_icons = false);
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-icons-off-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);

        // A tooltip under Back, after its delay.
        let (mut shell, _log) = sample(Lang::En, appearance);
        let back = layout(WINDOW_F, super::dock::Shown::default(), 232.0).back;
        shell.mouse = (back.x + back.w / 2.0, back.y + back.h / 2.0);
        shell.tip = Some((Hit::Back, std::time::Instant::now() - std::time::Duration::from_secs(1)));
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-tooltip-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);
    }
}

const WINDOW_F: (f32, f32) = (1280.0, 820.0);

/// A page with headings, text, a picture, a link and a button, in English and Korean.
#[cfg(feature = "celeris")]
const SAMPLE_PAGE: &str = r##"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="theme-color" content="#2b5a8c"><title>Rune sample page</title>
<style>
body { font-family: sans-serif; margin: 0; padding: 28px; background: #ffffff; color: #1d1d22; }
h1 { font-size: 30px; margin: 0 0 6px; }
h2 { font-size: 19px; margin: 22px 0 6px; color: #3b3f73; }
p { font-size: 15px; line-height: 1.6; margin: 6px 0; }
.lead { color: #5b5f6b; }
img { width: 320px; height: 160px; display: block; margin: 10px 0; }
button { background: #3b5bdb; color: #ffffff; border: 0; padding: 9px 18px; font-size: 15px; }
a { color: #3b5bdb; }
</style></head><body>
<header style="background:#2b5a8c;color:#ffffff;margin:-28px -28px 18px;padding:18px 28px"><h1 style="margin:0;color:#ffffff">Rune sample page</h1></header>
<p class="lead">A small local page with headings, text, a picture and a button.</p>
<h2>Reading</h2>
<p>Rune draws this page through the Celeris engine. The paragraph wraps across the card so that line length and spacing can be judged at both window sizes.</p>
<img src="/picture.png" alt="Gradient sample">
<p>한국어 문단도 함께 보입니다. 본문의 줄바꿈과 글꼴 크기를 확인하기 위한 예시입니다.</p>
<p><a href="/next">A link to the next page</a></p>
<button>Continue</button>
</body></html>"##;

/// Serves the sample page and its picture on loopback. Returns the page's URL.
#[cfg(feature = "celeris")]
fn serve_sample_page() -> String {
    use std::io::{Read, Write};
    use std::time::Duration;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let url = format!("http://{}/", listener.local_addr().expect("the address"));
    let picture = {
        let (w, h) = (320u32, 160u32);
        let mut rgba = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                rgba.extend_from_slice(&[(x * 255 / w) as u8, 90, (y * 255 / h) as u8, 255]);
            }
        }
        aurea_image::encode_png(&aurea_image::Image::new((w, h), rgba)).expect("the picture encodes")
    };
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 1024];
            while !bytes.windows(4).any(|window| window == b"\r\n\r\n") {
                match stream.read(&mut buffer) {
                    Ok(count) if count > 0 => bytes.extend_from_slice(&buffer[..count]),
                    _ => break,
                }
            }
            let request = String::from_utf8_lossy(&bytes);
            let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
            let (status, kind, body): (&str, &str, Vec<u8>) = if path == "/" {
                ("200 OK", "text/html; charset=utf-8", SAMPLE_PAGE.as_bytes().to_vec())
            } else if path == "/picture.png" {
                ("200 OK", "image/png", picture.clone())
            } else {
                ("404 Not Found", "text/plain", b"not found".to_vec())
            };
            let head = format!(
                "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&body);
        }
    });
    url
}

/// Renders the sample page into the selected tab's card through the Celeris engine,
/// and hands its frames to `shell`. The returned engine and queue must stay alive.
#[cfg(feature = "celeris")]
fn load_sample_page(shell: &mut Shell, size: (u32, u32), sb: f32) -> (crate::engine::celeris::CelerisEngine, crate::engine::EventQueue) {
    use std::sync::Arc;
    use std::time::Duration;
    use super::view::layout;
    use crate::engine::celeris::CelerisEngine;
    use crate::engine::{Engine, EngineCommand, event_queue};
    let url = serve_sample_page();
    let tab = shell.controller.snapshot().selected_tab().expect("a selected tab").id;
    let (sink, events) = event_queue(256, None);
    let family = shell.lang.font_family();
    let mut engine = CelerisEngine::new(sink, Arc::new(crate::engine::celeris::AureaMeasure::new(family))).expect("the engine starts");
    engine.handle(EngineCommand::CreateView { tab, profile: None });
    let page = layout((size.0 as f32, size.1 as f32), super::dock::Shown::default(), sb).page;
    engine.handle(EngineCommand::Resize { tab, x: 0, y: 0, width: page.w as u32, height: page.h as u32 });
    engine.handle(EngineCommand::Navigate { tab, generation: 1, url, post: None });
    let end = std::time::Instant::now() + Duration::from_secs(15);
    while engine.surfaces().frame(tab).is_none() {
        while events.try_recv().is_some() {}
        assert!(std::time::Instant::now() < end, "the sample page did not render");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The picture waits for the page image as well, so it is not drawn as a frame placeholder.
    let end = std::time::Instant::now() + Duration::from_secs(15);
    while engine.surfaces().images(tab).is_none_or(|images| images.is_empty()) {
        while events.try_recv().is_some() {}
        assert!(std::time::Instant::now() < end, "the sample picture did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(300));
    shell.surfaces = Some(engine.surfaces());
    (engine, events)
}

/// The window with a real page in its card: the base picture and the hover, focus,
/// collapsed-sidebar and tab-drag states, in both languages and both sizes.
#[cfg(feature = "celeris")]
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn real_page_pictures() {
    use super::TabPress;
    use super::view::{Hit, layout};
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui3".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    let themes = [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")];
    for (appearance, theme) in themes {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for size in [WINDOW, NARROW] {
                for state in ["page", "hover", "focus", "collapsed", "drag"] {
                    let (mut shell, _log) = sample(lang, appearance);
                    if state == "collapsed" {
                        shell.registry.borrow_mut().change_settings(|s| s.sidebar_collapsed = true);
                    }
                    let sb = shell.sidebar_w();
                    let (_engine, _events) = load_sample_page(&mut shell, size, sb);
                    let layout_now = layout((size.0 as f32, size.1 as f32), super::dock::Shown::default(), sb);
                    match state {
                        "hover" => {
                            let back = layout_now.back;
                            shell.mouse = (back.x + back.w / 2.0, back.y + back.h / 2.0);
                        }
                        "focus" => shell.focus = Some(Hit::Back),
                        "drag" => {
                            // The selected tab (fifth row) is dragged to the second row.
                            let tab = shell.controller.snapshot().tabs[4].id;
                            shell.tab_press = Some(TabPress { tab, origin: (sb / 2.0, 116.0 + 34.0 * 4.0), active: true });
                            shell.mouse = (sb / 2.0, 116.0 + 34.0 * 1.0);
                        }
                        _ => {}
                    }
                    let rgba = render(&mut shell, size);
                    write_png(&dir, &format!("{prefix}{theme}-{state}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
                }
            }
        }
    }
}

/// The settings card over the window, in both languages, themes and sizes.
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn settings_pictures() {
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui4".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for size in [WINDOW, NARROW] {
                let (mut shell, _log) = sample(lang, appearance);
                // The dock is the layout behind the card, as the user sees it.
                shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::Dock);
                shell.settings_open = true;
                let rgba = render(&mut shell, size);
                write_png(&dir, &format!("{prefix}{theme}-settings-{tag}-{}x{}.png", size.0, size.1), size, rgba);
                // The sites as a floating list, scrolled to the address bar's part.
                shell.registry.borrow_mut().change_settings(|s| {
                    s.sites_edge = crate::storage::settings::Edge::Left;
                    s.sites_names = true;
                    s.sites_style = crate::storage::settings::BarStyle::Floating;
                    s.bar_edge = crate::storage::settings::Edge::Top;
                });
                shell.settings_scroll = 420.0;
                let rgba = render(&mut shell, size);
                write_png(&dir, &format!("{prefix}{theme}-settings-bar-{tag}-{}x{}.png", size.0, size.1), size, rgba);
            }
        }
    }
}

/// The default look: six sites, a real page with a coloured header behind the dock, so the
/// blended bar takes the page's colour. Light and dark, English and Korean.
#[cfg(feature = "celeris")]
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn default_pictures() {
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui12".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            let size = WINDOW;
            let (mut shell, _log) = sample(lang, appearance);
            shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::Dock);
            // Six sites: keep the first six named tabs and close the rest.
            let snapshot = shell.controller.snapshot();
            for tab in snapshot.tabs.iter().skip(6) {
                shell.command(Command::CloseTab(tab.id));
            }
            let sb = shell.sidebar_w();
            let (_engine, _events) = load_sample_page(&mut shell, size, sb);
            let rgba = render(&mut shell, size);
            write_png(&dir, &format!("{prefix}default-{theme}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
        }
    }
}

/// A site's panel with a loaded page: its card shows the page's picture, the other card its title.
#[cfg(feature = "celeris")]
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn dock_page_cards_pictures() {
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui12".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            let size = WINDOW;
            let (mut shell, _log) = sample(lang, appearance);
            shell.registry.borrow_mut().change_settings(|s| s.tabs = crate::storage::settings::TabLayout::Dock);
            let sb = shell.sidebar_w();
            // A second page on the first page's host, so both cards belong to one site. It is
            // opened before the first is loaded, so the loaded page is the one on screen.
            // The first tab is the rust-lang.org page, the site the panel opens for.
            let loaded = shell.controller.snapshot().tabs[0].id;
            shell.command(Command::OpenTab { input: Some("https://www.rust-lang.org/book".to_string()) });
            shell.command(Command::SelectTab(loaded));
            let (_engine, _events) = load_sample_page(&mut shell, size, sb);
            shell.open_site = Some("rust-lang.org".to_string());
            let rgba = render(&mut shell, size);
            write_png(&dir, &format!("{prefix}cards-{theme}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
        }
    }
}

/// Like `render`, at `scale` device pixels per logical pixel: the picture is `size` times `scale`.
#[cfg(feature = "celeris")]
fn render_scaled(shell: &mut Shell, size: (u32, u32), scale: f32) -> Vec<u8> {
    let mut raster = CpuRasterizer::with_size(size);
    raster.configure(SurfaceInfo::with_size(size, scale)).expect("the surface takes its scale");
    {
        let mut ctx = raster.begin_frame().expect("a frame");
        view::draw(ctx.as_mut(), shell).expect("the window draws");
    }
    raster.end_frame().expect("the frame ends");
    raster
        .pixels()
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
        .collect()
}

/// The floating bar and the site's page cards over the sample page, at 100% and 150% scale,
/// light and dark, English and Korean.
#[cfg(feature = "celeris")]
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn sample_dock_pictures() {
    use crate::storage::settings::{BarStyle, Edge, TabLayout};
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui15".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    let size = WINDOW;
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for scale in [1.0f32, 1.5] {
                let suffix = if scale == 1.0 { String::new() } else { "-scale150".to_string() };
                let physical = ((size.0 as f32 * scale).round() as u32, (size.1 as f32 * scale).round() as u32);
                // The floating bar over the sample page.
                let (mut shell, _log) = sample(lang, appearance);
                shell.registry.borrow_mut().change_settings(|s| {
                    s.tabs = TabLayout::Dock;
                    s.sites_edge = Edge::Bottom;
                    s.bar_edge = Edge::Bottom;
                    s.bar_style = BarStyle::Floating;
                    s.sites_style = BarStyle::Floating;
                });
                let sb = shell.sidebar_w();
                let (_engine, _events) = load_sample_page(&mut shell, size, sb);
                let rgba = render_scaled(&mut shell, size, scale);
                write_png(&dir, &format!("{prefix}sample-float-{theme}-{tag}{suffix}-{}x{}.png", physical.0, physical.1), physical, rgba);
                // The cards of the site open over the sample page.
                let (mut shell, _log) = sample(lang, appearance);
                shell.registry.borrow_mut().change_settings(|s| {
                    s.tabs = TabLayout::Dock;
                    s.bar_style = BarStyle::Floating;
                    s.sites_style = BarStyle::Floating;
                });
                let sb = shell.sidebar_w();
                let loaded = shell.controller.snapshot().tabs[0].id;
                shell.command(Command::OpenTab { input: Some("https://www.rust-lang.org/book".to_string()) });
                shell.command(Command::SelectTab(loaded));
                let (_engine, _events) = load_sample_page(&mut shell, size, sb);
                shell.open_site = Some("rust-lang.org".to_string());
                let rgba = render_scaled(&mut shell, size, scale);
                write_png(&dir, &format!("{prefix}sample-cards-{theme}-{tag}{suffix}-{}x{}.png", physical.0, physical.1), physical, rgba);
            }
        }
    }
}

/// The one-line layout: plain, with the address panel open, and with many tabs.
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn oneline_pictures() {
    use crate::storage::settings::TabLayout;
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui4".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for size in [WINDOW, NARROW] {
                for state in ["oneline", "oneline-panel"] {
                    let (mut shell, _log) = sample(lang, appearance);
                    shell.registry.borrow_mut().change_settings(|s| s.tabs = TabLayout::OneLine);
                    if state == "oneline-panel" {
                        shell.editing = true;
                        shell.omnibox = TextInput::start("rust");
                    }
                    let rgba = render(&mut shell, size);
                    write_png(&dir, &format!("{prefix}{theme}-{state}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
                }
            }
        }
    }
}

/// The dock: fused and split, fixed and floating, light and dark, English and Korean.
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn dock_pictures() {
    use crate::storage::settings::{BarStyle, Edge, TabLayout};
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-ui9".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    // The last two open a panel: two new-tab pages, grouped under the host "newtab".
    let cases = [
        ("fused-bottom", Edge::Bottom, Edge::Bottom, BarStyle::Fixed, false),
        ("split-left-bottom", Edge::Left, Edge::Bottom, BarStyle::Fixed, false),
        ("float-bottom", Edge::Bottom, Edge::Bottom, BarStyle::Floating, false),
        ("float-left-top", Edge::Left, Edge::Top, BarStyle::Floating, false),
        ("pages-bottom", Edge::Bottom, Edge::Bottom, BarStyle::Fixed, true),
        ("pages-left", Edge::Left, Edge::Bottom, BarStyle::Fixed, true),
        ("wide-left-bottom", Edge::Left, Edge::Bottom, BarStyle::Fixed, false),
        ("wide-right-top", Edge::Right, Edge::Top, BarStyle::Floating, true),
        ("mixed-left-bottom", Edge::Left, Edge::Bottom, BarStyle::Floating, false),
    ];
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for size in [WINDOW, NARROW, (2560, 900)] {
                for (name, sites, bar, style, pages) in cases {
                    let (mut shell, _log) = sample(lang, appearance);
                    shell.registry.borrow_mut().change_settings(|s| {
                        s.tabs = TabLayout::Dock;
                        s.sites_edge = sites;
                        s.bar_edge = bar;
                        s.bar_style = style;
                        s.sites_style = if name.starts_with("mixed") { BarStyle::Fixed } else { style };
                        s.sites_names = name.starts_with("wide");
                    });
                    if pages {
                        shell.command(Command::OpenTab { input: None });
                        shell.command(Command::OpenTab { input: None });
                        shell.open_site = Some("newtab".to_string());
                    }
                    let rgba = render(&mut shell, size);
                    write_png(&dir, &format!("{prefix}dock-{name}-{theme}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
                }
            }
        }
    }
}

/// Stops the selected page for memory, as the engine does, so its notice shows.
fn stop_for_memory(shell: &mut Shell) {
    let tab = shell.controller.snapshot().selected_tab().expect("a selected tab").id;
    // `load_sample_page` navigates at generation 1.
    shell.controller.handle_event(crate::engine::EngineEvent::MemoryStopped { tab, generation: 1 });
}

/// The memory notice and the console over the sample page, in the floating layout with the
/// sites on the left and the bar at the bottom, and in both fixed layouts; light and dark,
/// English and Korean.
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn notice_console_pictures() {
    use crate::storage::settings::{BarStyle, Edge, TabLayout};
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-gui-shots".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let prefix = std::env::var("RUNE_SHOT_PREFIX").unwrap_or_default();
    let cases = [
        ("float-left-bottom", Edge::Left, Edge::Bottom, BarStyle::Floating),
        ("fixed-top", Edge::Top, Edge::Top, BarStyle::Fixed),
        ("fixed-left-bottom", Edge::Left, Edge::Bottom, BarStyle::Fixed),
        ("float-right-top", Edge::Right, Edge::Top, BarStyle::Floating),
        ("fixed-bottom", Edge::Bottom, Edge::Bottom, BarStyle::Fixed),
    ];
    let size = WINDOW;
    for (appearance, theme) in [(ThemeChoice::Light, "light"), (ThemeChoice::Dark, "dark")] {
        for (lang, tag) in [(Lang::En, "en"), (Lang::Ko, "ko")] {
            for (name, sites, bar, style) in cases {
                let (mut shell, _log) = sample(lang, appearance);
                shell.registry.borrow_mut().change_settings(|s| {
                    s.tabs = TabLayout::Dock;
                    s.sites_edge = sites;
                    s.bar_edge = bar;
                    s.bar_style = style;
                    s.sites_style = style;
                });
                let sb = shell.sidebar_w();
                let (_engine, _events) = load_sample_page(&mut shell, size, sb);
                stop_for_memory(&mut shell);
                shell.tools.open = true;
                let tab = shell.controller.snapshot().selected.expect("a selected tab");
                shell.tools.fill_for_test(tab);
                let rgba = render(&mut shell, size);
                write_png(&dir, &format!("{prefix}{name}-{theme}-{tag}-{}x{}.png", size.0, size.1), size, rgba);
            }
        }
    }
}

/// Every pane of the developer tools, at each side, over the sample page.
#[test]
#[ignore = "Writes PNG pictures of the window; run with --ignored"]
fn devtools_pictures() {
    use super::devtools::Pane;
    use crate::storage::settings::{BarStyle, Edge, TabLayout, ToolsSide};
    let dir = PathBuf::from(std::env::var("RUNE_SHOT_DIR").unwrap_or_else(|_| "D:/tmp/rune-gui-shots".into()));
    std::fs::create_dir_all(&dir).expect("the picture folder exists");
    let cases = [
        (Pane::Console, ToolsSide::Bottom, BarStyle::Floating, ThemeChoice::Dark, Lang::En),
        (Pane::Elements, ToolsSide::Bottom, BarStyle::Floating, ThemeChoice::Dark, Lang::En),
        (Pane::Network, ToolsSide::Bottom, BarStyle::Fixed, ThemeChoice::Light, Lang::Ko),
        (Pane::Storage, ToolsSide::Bottom, BarStyle::Fixed, ThemeChoice::Dark, Lang::Ko),
        (Pane::Speed, ToolsSide::Right, BarStyle::Floating, ThemeChoice::Light, Lang::En),
        (Pane::Elements, ToolsSide::Right, BarStyle::Fixed, ThemeChoice::Light, Lang::Ko),
        (Pane::Console, ToolsSide::Left, BarStyle::Floating, ThemeChoice::Light, Lang::Ko),
        (Pane::Network, ToolsSide::Left, BarStyle::Fixed, ThemeChoice::Dark, Lang::En),
    ];
    for (i, (pane, side, style, theme, lang)) in cases.into_iter().enumerate() {
        let (mut shell, _log) = sample(lang, theme);
        shell.registry.borrow_mut().change_settings(|s| {
            s.tabs = TabLayout::Dock;
            s.sites_edge = Edge::Left;
            s.bar_edge = Edge::Top;
            s.bar_style = style;
            s.sites_style = style;
            s.tools_side = side;
        });
        let sb = shell.sidebar_w();
        let (_engine, _events) = load_sample_page(&mut shell, WINDOW, sb);
        let tab = shell.controller.snapshot().selected.expect("a selected tab");
        shell.tools.open = true;
        shell.tools.pane = pane;
        shell.tools.fill_for_test(tab);
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("tools-{i}.png"), WINDOW, rgba);
    }
}

/// Rough frame costs and idle behaviour: the CPU rasterizer draws the window a few
/// dozen times per state and prints the average. Run with `--nocapture`.
#[test]
#[ignore = "Measures frame costs; run with --ignored --nocapture"]
fn frame_costs() {
    use std::time::Instant;
    const FRAMES: u32 = 60;
    let (mut shell, _log) = sample(Lang::En, ThemeChoice::Light);
    let size = WINDOW;
    let _ = render(&mut shell, size);
    let _ = render(&mut shell, size);
    let idle_busy = shell.anim.busy();
    let time = |label: &str, shell: &mut Shell, step: &dyn Fn(&mut Shell, u32)| {
        let start = Instant::now();
        for i in 0..FRAMES {
            step(shell, i);
            let _ = render(shell, size);
        }
        let per = start.elapsed().as_secs_f64() * 1000.0 / f64::from(FRAMES);
        eprintln!("{label}: {per:.2} ms per frame (CPU rasterizer, {}x{})", size.0, size.1);
    };
    time("idle window", &mut shell, &|_, _| {});
    eprintln!("animation busy while idle: {idle_busy} (selected loading: {}, tip: {:?}, ghosts: {})", shell.controller.snapshot().selected_tab().map(|t| t.state == crate::browser::tab::LoadState::Loading).unwrap_or(false), shell.tip.is_some(), shell.ghosts.len());
    time("hover a tab", &mut shell, &|s, i| {
        s.mouse = (100.0, 130.0 + (i % 2) as f32 * 36.0);
    });
    shell.mouse = (0.0, 0.0);
    time("panel open (typing)", &mut shell, &|s, _| {
        s.editing = true;
        s.omnibox = TextInput::start("rust");
    });
    shell.editing = false;
    time("tab switch", &mut shell, &|s, i| {
        let ids: Vec<_> = s.controller.snapshot().tabs.iter().map(|t| t.id).collect();
        let _ = s.command(Command::SelectTab(ids[(i as usize % 2) + 1]));
    });
    let (mut empty, _log) = Shell::for_test(sample_session(), Lang::En);
    let _ = render(&mut empty, size);
    let _ = render(&mut empty, size);
    let idle_session = Session {
        workspaces: vec![WorkspaceRecord {
            name: String::new(),
            profile: Some(DEFAULT_PROFILE),
            tabs: vec![TabRecord { url: crate::browser::navigation::NEW_TAB_URL.to_string(), title: String::new(), pinned: false }],
            selected: Some(0),
        }],
        current: 0,
    };
    let (mut settled, _log) = Shell::for_test(idle_session, Lang::En);
    settled.anim.set_instant(true);
    let _ = render(&mut settled, size);
    let _ = render(&mut settled, size);
    eprintln!("settled new-tab window busy: {}", settled.anim.busy());
    eprintln!("sample window (loading tab) busy: {}", empty.anim.busy());
}
