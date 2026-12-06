//! Window layout, hit testing and drawing.

use aurea::AureaResult;
use aurea::render::{DrawingContext, Font, FontWeight, Rect};

use super::draw::{self, Area, color};
use super::lang::Text;
use super::text_input::TextInput;
use super::{RenameTarget, Shell};
use crate::app::{Snapshot, TabSnapshot, WorkspaceSnapshot};
use crate::browser::downloads::{Download, DownloadState};
use crate::browser::{LoadState, TabId, WorkspaceId};

pub const SIDEBAR: f32 = 232.0;
/// How fast hover highlights fade in and out, per second.
const HOVER_RATE: f32 = 18.0;
/// How fast the context menu settles in.
const MENU_RATE: f32 = 22.0;

/// What eases on screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Anim {
    Hover(Hit),
    Menu,
}

/// The hover highlight of `hit`, eased: 0 untouched, 1 under the pointer.
fn hover(shell: &mut Shell, hit: Hit, hovered: Option<Hit>) -> f32 {
    let target = if hovered == Some(hit) { 1.0 } else { 0.0 };
    shell.anim.to(Anim::Hover(hit), target, HOVER_RATE)
}

/// Fills `area` with the hover colour faded in by `t`, over `under`.
fn highlight(
    ctx: &mut dyn DrawingContext,
    area: Area,
    under: aurea::render::Color,
    t: f32,
) -> AureaResult<()> {
    if t <= 0.0 {
        return Ok(());
    }
    draw::fill(ctx, area, draw::mix(under, color::HOVER, t))
}
const TOOLBAR: f32 = 46.0;
const BUTTON: f32 = 32.0;
const ROW: f32 = 34.0;
const WORKSPACES_TOP: f32 = 40.0;
const CHIP: f32 = 28.0;
const NEW_TAB_TOP: f32 = 76.0;
const ROWS_TOP: f32 = 118.0;
const CLOSE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hit {
    Back,
    /// The zoom indicator: a click resets the page's zoom.
    Zoom,
    Forward,
    Reload,
    Omnibox,
    NewTab,
    Tab(TabId),
    CloseTab(TabId),
    Workspace(WorkspaceId),
    NewWorkspace,
    Profile,
    Download(u64),
}

pub struct Layout {
    pub sidebar: Area,
    pub new_tab: Area,
    pub back: Area,
    pub forward: Area,
    pub reload: Area,
    pub omnibox: Area,
    pub page: Area,
    /// The console panel under the page, when open.
    pub console: Option<Area>,
}

const CONSOLE: f32 = 200.0;
const CONSOLE_LINE: f32 = 18.0;

pub fn layout((w, h): (f32, f32), console_open: bool) -> Layout {
    let console_h = if console_open {
        CONSOLE.min((h - TOOLBAR) / 2.0)
    } else {
        0.0
    };
    let content_x = SIDEBAR;
    let top = (TOOLBAR - BUTTON) / 2.0;
    let button = |i: f32| Area::new(content_x + 8.0 + i * (BUTTON + 4.0), top, BUTTON, BUTTON);
    let omnibox_x = content_x + 8.0 + 3.0 * (BUTTON + 4.0) + 6.0;
    Layout {
        sidebar: Area::new(0.0, 0.0, SIDEBAR, h),
        new_tab: Area::new(8.0, NEW_TAB_TOP, SIDEBAR - 16.0, ROW - 2.0),
        back: button(0.0),
        forward: button(1.0),
        reload: button(2.0),
        omnibox: Area::new(omnibox_x, top, (w - omnibox_x - 12.0).max(0.0), BUTTON),
        page: Area::new(
            content_x,
            TOOLBAR,
            (w - content_x).max(0.0),
            (h - TOOLBAR - console_h).max(0.0),
        ),
        console: console_open.then(|| {
            Area::new(
                content_x,
                h - console_h,
                (w - content_x).max(0.0),
                console_h,
            )
        }),
    }
}

fn row(index: usize) -> Area {
    Area::new(
        8.0,
        ROWS_TOP + index as f32 * ROW,
        SIDEBAR - 16.0,
        ROW - 2.0,
    )
}

/// How many downloads the foot of the sidebar lists; older ones drop off.
const DOWNLOAD_ROWS: usize = 3;
const DOWNLOADS_HEADER: f32 = 24.0;

/// The download rows, newest at the top, for a window `height` tall.
fn download_rows(height: f32, downloads: &[Download]) -> impl Iterator<Item = (Area, &Download)> {
    let shown = downloads.len().min(DOWNLOAD_ROWS);
    downloads.iter().take(shown).enumerate().map(move |(i, d)| {
        let y = height - 8.0 - (shown - i) as f32 * ROW;
        (Area::new(8.0, y, SIDEBAR - 16.0, ROW - 2.0), d)
    })
}

/// Where the downloads section starts; tabs stop above it.
fn downloads_top(height: f32, downloads: &[Download]) -> f32 {
    match downloads.len().min(DOWNLOAD_ROWS) {
        0 => height,
        shown => height - 8.0 - shown as f32 * ROW - DOWNLOADS_HEADER,
    }
}

fn profile_area() -> Area {
    Area::new(8.0, 6.0, SIDEBAR - 16.0, 30.0)
}

fn chip(index: usize) -> Area {
    Area::new(
        16.0 + index as f32 * (CHIP + 6.0),
        WORKSPACES_TOP,
        CHIP,
        CHIP,
    )
}

/// What a workspace is called: its name, or "Workspace n".
pub fn workspace_label(shell: &Shell, workspace: &WorkspaceSnapshot, index: usize) -> String {
    if workspace.name.is_empty() {
        shell
            .lang
            .text(Text::WorkspaceNumber)
            .replace("{}", &(index + 1).to_string())
    } else {
        workspace.name.clone()
    }
}

/// What fits on a workspace's chip: its initial, or its number.
fn chip_text(workspace: &WorkspaceSnapshot, index: usize) -> String {
    workspace
        .name
        .chars()
        .next()
        .map_or_else(|| (index + 1).to_string(), |c| c.to_uppercase().collect())
}

fn close_button(row: Area) -> Area {
    Area::new(
        row.right() - CLOSE - 4.0,
        row.y + (row.h - CLOSE) / 2.0,
        CLOSE,
        CLOSE,
    )
}

/// The visible controls from the last frame, reused for pointer motion.
#[derive(Default)]
pub struct Hits {
    regions: Vec<(Area, Hit)>,
}

impl Hits {
    fn new(size: (f32, f32), snapshot: &Snapshot, downloads: &[Download], zoom: f32) -> Self {
        let l = layout(size, false);
        let mut regions = vec![
            (l.back, Hit::Back),
            (l.forward, Hit::Forward),
            (l.reload, Hit::Reload),
            (l.omnibox, Hit::Omnibox),
            (l.new_tab, Hit::NewTab),
            (profile_area(), Hit::Profile),
        ];
        for (i, workspace) in snapshot.workspaces.iter().enumerate() {
            let area = chip(i);
            if area.right() > l.sidebar.right() {
                break;
            }
            regions.push((area, Hit::Workspace(workspace.id)));
        }
        let add = chip(snapshot.workspaces.len());
        if add.right() <= l.sidebar.right() {
            regions.push((add, Hit::NewWorkspace));
        }
        for (area, download) in download_rows(size.1, downloads) {
            regions.push((area, Hit::Download(download.id)));
        }
        if zoom != 1.0 {
            regions.insert(0, (zoom_area(&l), Hit::Zoom));
        }
        let tabs_end = downloads_top(size.1, downloads);
        for (i, tab) in snapshot.tabs.iter().enumerate() {
            let area = row(i);
            if area.bottom() > tabs_end {
                break;
            }
            regions.push((close_button(area), Hit::CloseTab(tab.id)));
            regions.push((area, Hit::Tab(tab.id)));
        }
        Self { regions }
    }

    pub fn at(&self, point: (f32, f32)) -> Option<Hit> {
        self.regions
            .iter()
            .find(|(area, _)| area.contains(point))
            .map(|(_, hit)| *hit)
    }
}

pub fn hit_test(
    size: (f32, f32),
    snapshot: &Snapshot,
    downloads: &[Download],
    zoom: f32,
    point: (f32, f32),
) -> Option<Hit> {
    Hits::new(size, snapshot, downloads, zoom).at(point)
}

/// The zoom indicator at the right end of the address field.
fn zoom_area(l: &Layout) -> Area {
    Area::new(l.omnibox.right() - 64.0, l.omnibox.y + 3.0, 60.0, (l.omnibox.h - 6.0).max(0.0))
}

pub fn draw(ctx: &mut dyn DrawingContext, shell: &mut Shell) -> AureaResult<()> {
    shell.anim.frame();
    let size = (ctx.width() as f32, ctx.height() as f32);
    shell.size = size;
    let l = layout(size, shell.console_open);
    shell.sync_viewport(l.page);
    let snapshot = shell.controller.snapshot();
    shell.images.retain(&snapshot.tabs);
    let family = shell.lang.font_family();
    let ui = Font::new(family, 13.0);
    let zoom = shell.zoom_of(snapshot.selected_tab().map(|t| t.id));
    shell.hits = Hits::new(size, &snapshot, shell.downloads.items(), zoom);
    let hovered = shell.hits.at(shell.mouse);

    sidebar(ctx, &l, &snapshot, shell, hovered, &ui)?;
    shell.ime_area = toolbar(ctx, &l, &snapshot, shell, hovered, &ui)?;
    zoom_indicator(ctx, &l, shell, hovered, &ui)?;
    if let Some(caret) = rename_field(ctx, shell, &ui)? {
        shell.ime_area = Some(caret);
    }
    page(ctx, l.page, &snapshot, shell)?;
    // A focused page field places the input method's candidate window beside it.
    #[cfg(feature = "celeris")]
    if shell.page_focus
        && !shell.editing
        && shell.rename.is_none()
        && let Some(tab) = shell.selected()
        && let Some([x, y, w, h]) = shell.surfaces.as_ref().and_then(|s| s.caret(tab))
    {
        let scroll = shell.scroll_of(tab);
        shell.ime_area = Some(Rect::new(l.page.x + x, l.page.y + y - scroll, w, h));
    }
    find_bar(ctx, &l, &snapshot, shell, &ui)?;
    loading_bar(ctx, l.page, &snapshot, shell)?;
    if let Some(area) = l.console {
        console(ctx, area, &snapshot, shell, &ui)?;
    }
    if shell.menu.is_some() {
        let t = shell.anim.to(Anim::Menu, 1.0, MENU_RATE);
        if let Some(menu) = &shell.menu {
            menu.draw(ctx, size, shell.mouse, &ui, t)?;
        }
    }
    Ok(())
}

fn sidebar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
) -> AureaResult<()> {
    draw::fill(ctx, l.sidebar, color::SIDEBAR)?;
    draw::fill(
        ctx,
        Area::new(l.sidebar.right() - 1.0, 0.0, 1.0, l.sidebar.h),
        color::BORDER,
    )?;

    let profile = profile_area();
    let t = hover(shell, Hit::Profile, hovered);
    highlight(ctx, profile, color::SIDEBAR, t)?;
    let dot = draw::profile_color(snapshot.profile);
    draw::fill(
        ctx,
        Area::new(profile.x + 8.0, profile.y + profile.h / 2.0 - 4.0, 8.0, 8.0),
        dot,
    )?;
    let name = shell.profile_label();
    let label = Area::new(profile.x + 24.0, profile.y, profile.w - 40.0, profile.h);
    draw::label(ctx, &name, label, ui, color::DIM)?;
    let caret = Area::new(profile.right() - 20.0, profile.y, 16.0, profile.h);
    draw::centred(ctx, "▾", caret, ui, color::DIM)?;

    for (i, workspace) in snapshot.workspaces.iter().enumerate() {
        let c = chip(i);
        if c.right() > l.sidebar.right() {
            break;
        }
        let current = workspace.id == snapshot.workspace;
        let t = hover(shell, Hit::Workspace(workspace.id), hovered);
        if current {
            draw::fill(ctx, c, color::SELECTED)?;
            draw::outline(ctx, c, 2.0, color::ACCENT)?;
        } else {
            highlight(ctx, c, color::SIDEBAR, t)?;
        }
        let tint = if current { color::TEXT } else { color::DIM };
        draw::centred(ctx, &chip_text(workspace, i), c, ui, tint)?;
        // Whose profile the workspace browses with.
        let dot = Area::new(c.right() - 7.0, c.bottom() - 7.0, 5.0, 5.0);
        draw::fill(ctx, dot, draw::profile_color(workspace.profile))?;
    }
    let add = chip(snapshot.workspaces.len());
    if add.right() <= l.sidebar.right() {
        let t = hover(shell, Hit::NewWorkspace, hovered);
        highlight(ctx, add, color::SIDEBAR, t)?;
        draw::centred(ctx, "+", add, ui, color::DIM)?;
    }

    let t = hover(shell, Hit::NewTab, hovered);
    highlight(ctx, l.new_tab, color::SIDEBAR, t)?;
    let plus = Area::new(l.new_tab.x + 10.0, l.new_tab.y, 16.0, l.new_tab.h);
    draw::centred(ctx, "+", plus, ui, color::TEXT)?;
    let text = Area::new(
        plus.right() + 8.0,
        l.new_tab.y,
        l.new_tab.w - 40.0,
        l.new_tab.h,
    );
    draw::label(ctx, shell.lang.text(Text::NewTab), text, ui, color::TEXT)?;

    let tabs_end = downloads_top(l.sidebar.h, shell.downloads.items());
    for (i, tab) in snapshot.tabs.iter().enumerate() {
        let r = row(i);
        if r.bottom() > tabs_end {
            break;
        }
        let selected = snapshot.selected == Some(tab.id);
        let hot = matches!(hovered, Some(Hit::Tab(id) | Hit::CloseTab(id)) if id == tab.id);
        let row_hover = if hot { Some(Hit::Tab(tab.id)) } else { None };
        let t = hover(shell, Hit::Tab(tab.id), row_hover);
        if selected {
            draw::fill(ctx, r, color::SELECTED)?;
            draw::outline(ctx, r, 1.0, color::BORDER)?;
        } else {
            highlight(ctx, r, color::SIDEBAR, t)?;
        }
        site_icon(
            ctx,
            Area::new(r.x + 6.0, r.y + r.h / 2.0 - 8.0, 16.0, 16.0),
            tab,
            shell,
        )?;
        let text_w = r.w - 30.0 - if selected || hot { CLOSE + 4.0 } else { 0.0 };
        let label = Area::new(r.x + 26.0, r.y, text_w, r.h);
        draw::label(ctx, &tab_label(shell, tab), label, ui, color::TEXT)?;
        if selected || hot {
            let close = close_button(r);
            let t = hover(shell, Hit::CloseTab(tab.id), hovered);
            let under = if selected {
                color::SELECTED
            } else {
                color::HOVER
            };
            highlight(ctx, close, under, t)?;
            draw::centred(ctx, "×", close, ui, color::DIM)?;
        }
    }
    downloads(ctx, l.sidebar.h, shell, hovered, ui)
}

/// The latest downloads at the foot of the sidebar.
fn downloads(
    ctx: &mut dyn DrawingContext,
    height: f32,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
) -> AureaResult<()> {
    let items: Vec<Download> = shell
        .downloads
        .items()
        .iter()
        .take(DOWNLOAD_ROWS)
        .cloned()
        .collect();
    if items.is_empty() {
        return Ok(());
    }
    let top = downloads_top(height, &items);
    draw::fill(
        ctx,
        Area::new(16.0, top, SIDEBAR - 32.0, 1.0),
        color::BORDER,
    )?;
    let small = Font::new(shell.lang.font_family(), 11.0);
    let header = Area::new(16.0, top + 2.0, SIDEBAR - 32.0, DOWNLOADS_HEADER - 2.0);
    draw::label(
        ctx,
        shell.lang.text(Text::Downloads),
        header,
        &small,
        color::DIM,
    )?;
    for (r, download) in download_rows(height, &items) {
        let t = hover(shell, Hit::Download(download.id), hovered);
        highlight(ctx, r, color::SIDEBAR, t)?;
        let icon = Area::new(r.x + 6.0, r.y + r.h / 2.0 - 8.0, 16.0, 16.0);
        let (glyph, mut tile, status) = match download.state {
            DownloadState::Active => ("↓", color::ACCENT, Some(Text::Downloading)),
            DownloadState::Done => ("↓", color::DIM, None),
            DownloadState::Failed => ("!", color::ERROR, Some(Text::DownloadFailed)),
        };
        if download.state == DownloadState::Active {
            shell.anim.keep_busy();
            let pulse = (shell.anim.time() * 5.0).sin() * 0.5 + 0.5;
            tile = draw::mix(tile, color::SIDEBAR, pulse * 0.5);
        }
        draw::fill(ctx, icon, tile)?;
        draw::centred(ctx, glyph, icon, &small, color::FIELD)?;
        let status_w = if status.is_some() { 76.0 } else { 0.0 };
        let name = Area::new(r.x + 26.0, r.y, r.w - 30.0 - status_w, r.h);
        draw::label(ctx, &download.name(), name, ui, color::TEXT)?;
        if let Some(status) = status {
            let tint = if download.state == DownloadState::Failed {
                color::ERROR
            } else {
                color::DIM
            };
            let at = Area::new(r.right() - status_w, r.y, status_w - 4.0, r.h);
            draw::label(ctx, shell.lang.text(status), at, &small, tint)?;
        }
    }
    Ok(())
}

/// The host of a web URL, without `www.`.
fn host(url: &str) -> Option<&str> {
    let rest = url.split_once("://")?.1;
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit_once('@').map_or(host, |(_, h)| h);
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

/// A tile with the site's initial, standing in for a favicon; it pulses
/// while the page loads.
fn site_icon(
    ctx: &mut dyn DrawingContext,
    a: Area,
    tab: &TabSnapshot,
    shell: &mut Shell,
) -> AureaResult<()> {
    let small = Font::new(shell.lang.font_family(), 10.0);
    if let Some(icon) = tab
        .favicon
        .as_ref()
        .filter(|_| tab.state != LoadState::Internal)
    {
        let image = shell.images.favicon(tab.id, icon);
        return ctx.draw_image_rect(image, a.rect());
    }
    let Some(host) = host(&tab.url).filter(|_| tab.state != LoadState::Internal) else {
        draw::fill(ctx, a, color::HOVER)?;
        return draw::centred(ctx, "+", a, &small, color::DIM);
    };
    let mut tile = draw::site_color(host);
    if tab.state == LoadState::Loading {
        shell.anim.keep_busy();
        let pulse = (shell.anim.time() * 5.0).sin() * 0.5 + 0.5;
        tile = draw::mix(tile, color::SIDEBAR, pulse * 0.6);
    }
    draw::fill(ctx, a, tile)?;
    let letter: String = host
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    draw::centred(ctx, &letter, a, &small, color::FIELD)
}

/// A thin bar sliding along the top of the page while it loads.
fn loading_bar(
    ctx: &mut dyn DrawingContext,
    page: Area,
    snapshot: &Snapshot,
    shell: &mut Shell,
) -> AureaResult<()> {
    if !snapshot
        .selected_tab()
        .is_some_and(|t| t.state == LoadState::Loading)
    {
        return Ok(());
    }
    shell.anim.keep_busy();
    let track = Area::new(page.x, page.y, page.w, 2.0);
    let phase = (shell.anim.time() * 0.8).fract();
    let width = page.w * 0.3;
    let x = page.x + (phase * 1.3 - 0.3) * page.w;
    let left = x.max(track.x);
    let right = (x + width).min(track.right());
    if right > left {
        draw::fill(
            ctx,
            Area::new(left, track.y, right - left, track.h),
            color::ACCENT,
        )?;
    }
    Ok(())
}

fn tab_label(shell: &Shell, tab: &TabSnapshot) -> String {
    if tab.state == LoadState::Internal {
        shell.lang.text(Text::NewTabTitle).to_string()
    } else {
        tab.label().to_string()
    }
}

fn toolbar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
) -> AureaResult<Option<Rect>> {
    let bar = Area::new(l.page.x, 0.0, l.page.w, TOOLBAR);
    draw::fill(ctx, bar, color::TOOLBAR)?;
    draw::fill(
        ctx,
        Area::new(bar.x, TOOLBAR - 1.0, bar.w, 1.0),
        color::BORDER,
    )?;

    let tab = snapshot.selected_tab();
    let can_back = tab.is_some_and(|t| t.can_go_back);
    let can_forward = tab.is_some_and(|t| t.can_go_forward);
    let loading = tab.is_some_and(|t| t.state == LoadState::Loading);
    let arrows = Font::new(shell.lang.font_family(), 16.0);
    let t = hover(shell, Hit::Back, hovered);
    button(ctx, l.back, "←", can_back, t, &arrows)?;
    let t = hover(shell, Hit::Forward, hovered);
    button(ctx, l.forward, "→", can_forward, t, &arrows)?;
    let reload = if loading { "×" } else { "↻" };
    let can_reload = tab.is_some_and(|t| t.state != LoadState::Internal);
    let t = hover(shell, Hit::Reload, hovered);
    button(ctx, l.reload, reload, can_reload, t, &arrows)?;

    let field = l.omnibox;
    draw::fill(ctx, field, color::FIELD)?;
    if shell.editing {
        draw::outline(ctx, field, 2.0, color::ACCENT)?;
    } else {
        draw::outline(ctx, field, 1.0, color::BORDER)?;
    }
    let inner = Area::new(field.x + 12.0, field.y, field.w - 24.0, field.h);
    if shell.editing {
        let hint = shell.lang.text(Text::OmniboxPlaceholder);
        return text_field(ctx, field, inner, &mut shell.omnibox, hint, ui).map(Some);
    }
    let shown = tab
        .filter(|t| t.state != LoadState::Internal)
        .map(|t| t.url.clone())
        .unwrap_or_default();
    if shown.is_empty() {
        let hint = shell.lang.text(Text::OmniboxPlaceholder);
        draw::label(ctx, hint, inner, ui, color::FAINT)?;
    } else {
        origin(ctx, inner, &shown, shell, ui)?;
    }
    Ok(None)
}

/// The address at rest: the host stands out, the rest is quiet, `https://`
/// is implied, and a page over plain `http://` is marked not secure.
fn origin(
    ctx: &mut dyn DrawingContext,
    inner: Area,
    url: &str,
    shell: &Shell,
    ui: &Font,
) -> AureaResult<()> {
    let Some((scheme, rest)) = url.split_once("://") else {
        return draw::label(ctx, url, inner, ui, color::TEXT);
    };
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(host_end);
    let mut x = inner.x;
    if scheme == "http" {
        let tag = shell.lang.text(Text::NotSecure);
        let w = ctx.measure_text(tag, ui)?.width + 12.0;
        let chip = Area::new(x - 4.0, inner.y + 8.0, w, inner.h - 16.0);
        draw::fill(ctx, chip, draw::mix(color::FIELD, color::ERROR, 0.12))?;
        draw::centred(ctx, tag, chip, ui, color::ERROR)?;
        x = chip.right() + 8.0;
    } else if scheme != "https" {
        let prefix = format!("{scheme}://");
        draw::label(
            ctx,
            &prefix,
            Area::new(x, inner.y, inner.right() - x, inner.h),
            ui,
            color::DIM,
        )?;
        x += ctx.measure_text(&prefix, ui)?.width;
    }
    let host_w = ctx.measure_text(host, ui)?.width;
    draw::label(
        ctx,
        host,
        Area::new(x, inner.y, inner.right() - x, inner.h),
        ui,
        color::TEXT,
    )?;
    let x = x + host_w;
    if !path.is_empty() && x < inner.right() {
        draw::label(
            ctx,
            path,
            Area::new(x, inner.y, inner.right() - x, inner.h),
            ui,
            color::DIM,
        )?;
    }
    Ok(())
}

/// A field being typed in: its text, the input method's composition
/// underlined after it, and the caret. Returns the caret area.
fn text_field(
    ctx: &mut dyn DrawingContext,
    field: Area,
    inner: Area,
    input: &mut TextInput,
    placeholder: &str,
    ui: &Font,
) -> AureaResult<Rect> {
    input.edit.clamp(&input.text);
    let preedit = input.edit.preedit();
    let selection = input.edit.selection();
    let composing = !preedit.is_empty();
    let before = if composing {
        selection.start
    } else {
        input.edit.caret()
    };
    let after = if composing { selection.end } else { before };
    let shown = if composing {
        format!(
            "{}{}{}",
            &input.text[..before],
            preedit,
            &input.text[after..]
        )
    } else {
        input.text.clone()
    };
    let shaped = aurea::render::shape_text(&shown, ui)?;
    let in_preedit = input.edit.preedit_caret().unwrap_or(preedit.len());
    let preedit_bytes = preedit.len();
    let caret = shaped.caret_x(before + in_preedit);
    let width = inner.w.max(0.0);
    let scroll = input
        .edit
        .scroll
        .min(caret)
        .max(caret - (width - 1.0).max(0.0));
    input.edit.scroll = scroll.clamp(0.0, (shaped.width - width + 1.0).max(0.0));
    let x = inner.x - input.edit.scroll;
    let line = Area::new(inner.x, field.y + 7.0, width, (field.h - 14.0).max(0.0));
    let caret_x = (x + caret).clamp(inner.x, inner.x + width);

    ctx.save()?;
    let result = (|| {
        ctx.clip_rect(inner.rect())?;
        if input.edit.has_selection() && !composing {
            for (left, right) in shaped.selection_spans(selection) {
                draw::fill(
                    ctx,
                    Area::new(x + left, line.y, right - left, line.h),
                    aurea::render::Color::rgb(200, 218, 250),
                )?;
            }
        }
        if shown.is_empty() {
            draw::label(ctx, placeholder, inner, ui, color::FAINT)?;
        } else {
            draw::text(
                ctx,
                &shown,
                x,
                inner.y + (inner.h - ui.size) / 2.0,
                ui,
                color::TEXT,
            )?;
        }
        if composing {
            for (left, right) in shaped.selection_spans(before..before + preedit_bytes) {
                draw::fill(
                    ctx,
                    Area::new(x + left, line.bottom() - 2.0, right - left, 2.0),
                    color::TEXT,
                )?;
            }
        }
        draw::fill(ctx, Area::new(caret_x, line.y, 1.0, line.h), color::TEXT)
    })();
    let restored = ctx.restore();
    result?;
    restored?;
    Ok(Rect::new(caret_x, line.y, 1.0, line.h))
}

/// The page's zoom, when it is not 100%, at the end of the address field; hovering
/// it shows that a click resets it.
fn zoom_indicator(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    shell: &Shell,
    hovered: Option<Hit>,
    ui: &Font,
) -> AureaResult<()> {
    let zoom = shell.zoom_of(shell.selected());
    if zoom == 1.0 {
        return Ok(());
    }
    let area = zoom_area(l);
    let hover = hovered == Some(Hit::Zoom);
    draw::fill(ctx, area, if hover { color::HOVER } else { color::FIELD })?;
    let percent = format!("{}%", (zoom * 100.0).round());
    draw::label(ctx, &percent, area, ui, color::ACCENT)?;
    if hover {
        let tip = Area::new(area.right() - 200.0, TOOLBAR + 4.0, 200.0, 24.0);
        draw::fill(ctx, tip, color::TEXT)?;
        let hint = shell.lang.text(Text::ZoomReset);
        draw::label(ctx, hint, Area::new(tip.x + 8.0, tip.y, tip.w - 16.0, tip.h), ui, color::FIELD)?;
    }
    Ok(())
}

/// The find bar at the top right of the page, with its matches outlined and
/// the count beside the field. Returns nothing; the caret becomes the IME area.
fn find_bar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &mut Shell,
    ui: &Font,
) -> AureaResult<()> {
    let scroll = snapshot.selected_tab().map_or(0.0, |t| shell.scroll_of(t.id));
    let placeholder = shell.lang.text(Text::FindPlaceholder);
    let none = shell.lang.text(Text::FindNoMatches);
    let Some(find) = shell.find.as_mut() else { return Ok(()) };
    let page = l.page;
    for (index, m) in find.matches.iter().enumerate() {
        let area = Area::new(page.x + m.x, page.y + m.y - scroll, m.width, m.height);
        if area.y < page.y || area.bottom() > page.bottom() {
            continue;
        }
        let c = if index == find.current { color::ACCENT } else { color::FAINT };
        draw::outline(ctx, area, 2.0, c)?;
    }
    let bar = Area::new(page.right() - 300.0, page.y + 8.0, 288.0, 28.0);
    draw::fill(ctx, bar, color::FIELD)?;
    draw::outline(ctx, bar, 1.0, color::BORDER)?;
    let inner = Area::new(bar.x + 6.0, bar.y, bar.w - 96.0, bar.h);
    let caret = text_field(ctx, bar, inner, &mut find.input, placeholder, ui)?;
    let count = if find.input.text.is_empty() {
        String::new()
    } else if find.matches.is_empty() {
        none.to_string()
    } else {
        format!("{}/{}", find.current + 1, find.matches.len())
    };
    draw::label(ctx, &count, Area::new(bar.right() - 86.0, bar.y, 80.0, bar.h), ui, color::DIM)?;
    shell.ime_area = Some(caret);
    Ok(())
}

/// Where a rename field goes: over the profile label, or over the new-tab
/// row just under the workspace strip.
pub fn rename_area(target: RenameTarget) -> Area {
    match target {
        RenameTarget::Profile(_) => profile_area(),
        RenameTarget::Workspace(_) => Area::new(8.0, NEW_TAB_TOP, SIDEBAR - 16.0, ROW - 2.0),
    }
}

/// The rename field, when one is open. Returns its caret area.
fn rename_field(
    ctx: &mut dyn DrawingContext,
    shell: &mut Shell,
    ui: &Font,
) -> AureaResult<Option<Rect>> {
    let Some(rename) = &mut shell.rename else {
        return Ok(None);
    };
    let field = rename_area(rename.target);
    draw::fill(ctx, field, color::FIELD)?;
    draw::outline(ctx, field, 2.0, color::ACCENT)?;
    let inner = Area::new(field.x + 10.0, field.y, field.w - 20.0, field.h);
    let hint = match rename.target {
        RenameTarget::Profile(_) => shell.lang.text(Text::ProfileName),
        RenameTarget::Workspace(_) => shell.lang.text(Text::WorkspaceName),
    };
    text_field(ctx, field, inner, &mut rename.input, hint, ui).map(Some)
}

/// A toolbar button; `hot` is its eased hover, 0..1.
fn button(
    ctx: &mut dyn DrawingContext,
    a: Area,
    glyph: &str,
    enabled: bool,
    hot: f32,
    font: &Font,
) -> AureaResult<()> {
    if enabled {
        highlight(ctx, a, color::TOOLBAR, hot)?;
    }
    let c = if enabled { color::TEXT } else { color::FAINT };
    draw::centred(ctx, glyph, a, font, c)
}

fn page(
    ctx: &mut dyn DrawingContext,
    a: Area,
    snapshot: &Snapshot,
    shell: &Shell,
) -> AureaResult<()> {
    let family = shell.lang.font_family();
    let Some(tab) = snapshot.selected_tab() else {
        return draw::fill(ctx, a, color::PAGE);
    };
    match &tab.state {
        LoadState::Internal => new_tab_page(ctx, a, shell),
        LoadState::Failed(message) => {
            message_page(ctx, a, shell.lang.text(Text::LoadFailed), message, shell)
        }
        LoadState::Crashed => message_page(ctx, a, shell.lang.text(Text::Crashed), "", shell),
        LoadState::Loading | LoadState::Ready | LoadState::Unloaded => {
            if shell.paint_frame(ctx, a, tab.id, family)? {
                return Ok(());
            }
            draw::fill(ctx, a, color::PAGE)?;
            let ui = Font::new(family, 14.0);
            draw::centred(ctx, shell.lang.text(Text::Loading), a, &ui, color::DIM)
        }
    }
}

fn new_tab_page(ctx: &mut dyn DrawingContext, a: Area, shell: &Shell) -> AureaResult<()> {
    draw::fill(ctx, a, color::PAGE)?;
    let family = shell.lang.font_family();
    let title = Font::new(family, 40.0).with_weight(FontWeight::Bold);
    let hint = Font::new(family, 14.0);
    let mid = a.y + a.h * 0.38;
    draw::centred(
        ctx,
        "Rune",
        Area::new(a.x, mid - 50.0, a.w, 50.0),
        &title,
        color::TEXT,
    )?;
    let line = Area::new(a.x, mid + 10.0, a.w, 24.0);
    draw::centred(
        ctx,
        shell.lang.text(Text::NewTabHint),
        line,
        &hint,
        color::DIM,
    )
}

fn message_page(
    ctx: &mut dyn DrawingContext,
    a: Area,
    headline: &str,
    detail: &str,
    shell: &Shell,
) -> AureaResult<()> {
    draw::fill(ctx, a, color::PAGE)?;
    let family = shell.lang.font_family();
    let big = Font::new(family, 20.0).with_weight(FontWeight::Bold);
    let small = Font::new(family, 13.0);
    let x = a.x + 48.0;
    let y = a.y + a.h * 0.3;
    draw::text(ctx, headline, x, y, &big, color::TEXT)?;
    if !detail.is_empty() {
        draw::label(
            ctx,
            detail,
            Area::new(x, y + 36.0, a.w - 96.0, 20.0),
            &small,
            color::ERROR,
        )?;
    }
    let hint = shell.lang.text(Text::ReloadHint);
    draw::text(ctx, hint, x, y + 64.0, &small, color::DIM)
}

/// Messages from the selected page's scripts, newest at the bottom.
fn console(
    ctx: &mut dyn DrawingContext,
    a: Area,
    snapshot: &Snapshot,
    shell: &Shell,
    ui: &Font,
) -> AureaResult<()> {
    draw::fill(ctx, a, color::TOOLBAR)?;
    draw::fill(ctx, Area::new(a.x, a.y, a.w, 1.0), color::BORDER)?;
    let title = Area::new(a.x + 12.0, a.y + 4.0, a.w - 24.0, 22.0);
    draw::label(ctx, shell.lang.text(Text::Console), title, ui, color::DIM)?;

    let mono_family = if cfg!(windows) {
        "Consolas"
    } else if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVuSansMono"
    };
    let mono = Font::new(mono_family, 12.0);
    let body = Area::new(a.x + 12.0, a.y + 30.0, a.w - 24.0, a.h - 36.0);
    let lines = snapshot
        .selected
        .and_then(|t| shell.console.get(&t))
        .map_or(&[][..], Vec::as_slice);
    if lines.is_empty() {
        let empty = shell.lang.text(Text::NoConsoleMessages);
        return draw::text(ctx, empty, body.x, body.y, &mono, color::FAINT);
    }
    let fits = (body.h / CONSOLE_LINE).floor().max(0.0) as usize;
    let start = lines.len().saturating_sub(fits);
    ctx.save()?;
    ctx.clip_rect(body.rect())?;
    let mut result = Ok(());
    for (i, (level, message)) in lines[start..].iter().enumerate() {
        let tint = match level.as_str() {
            "error" => color::ERROR,
            "warn" => color::WARN,
            _ => color::TEXT,
        };
        let y = body.y + i as f32 * CONSOLE_LINE;
        // One row per message: line breaks inside it become spaces.
        let flat = message.replace(['\r', '\n'], " ");
        result = draw::text(ctx, &flat, body.x, y, &mono, tint);
        if result.is_err() {
            break;
        }
    }
    ctx.restore()?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_hits_only_cover_visible_chips() {
        let snapshot = Snapshot {
            profile: None,
            workspace: WorkspaceId::new(1),
            tabs: Vec::new(),
            selected: None,
            workspaces: (1..=100)
                .map(|id| WorkspaceSnapshot {
                    id: WorkspaceId::new(id),
                    profile: None,
                    name: String::new(),
                    tab_count: 0,
                })
                .collect(),
        };
        let hits = Hits::new((1280.0, 820.0), &snapshot, &[], 1.0);
        assert_eq!(
            hits.at((20.0, 50.0)),
            Some(Hit::Workspace(WorkspaceId::new(1)))
        );
        assert_eq!(hits.at((260.0, 50.0)), None);
        assert!(hits.regions.len() < 15);
    }
}
