//! Offscreen pictures of the whole window, with fixed sample data.
//!
//! `cargo test --lib ui::shots -- --ignored` writes PNGs to `D:/tmp/rune-ui/`
//! (or `RUNE_SHOT_DIR`), named `<prefix><theme>-<lang>-<width>x<height>.png` plus
//! the scenario pictures. `RUNE_SHOT_PREFIX` puts a prefix on every name.

use std::path::PathBuf;

use aurea::render::{CpuRasterizer, Renderer};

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
fn sample(lang: Lang, appearance: ThemeChoice) -> (Shell, FakeLog) {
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
fn render(shell: &mut Shell, size: (u32, u32)) -> Vec<u8> {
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
    let png = aurea_image::encode_png(&aurea_image::Image::new(size.0, size.1, rgba)).expect("the picture encodes");
    std::fs::write(dir.join(name), png).expect("the picture is written");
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
        let back = layout(WINDOW_F, false, 232.0).back;
        shell.mouse = (back.x + back.w / 2.0, back.y + back.h / 2.0);
        shell.tip = Some((Hit::Back, std::time::Instant::now() - std::time::Duration::from_secs(1)));
        let rgba = render(&mut shell, WINDOW);
        write_png(&dir, &format!("{prefix}{theme}-tooltip-en-{}x{}.png", WINDOW.0, WINDOW.1), WINDOW, rgba);
    }
}

const WINDOW_F: (f32, f32) = (1280.0, 820.0);
