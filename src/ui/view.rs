//! Window layout, hit testing and drawing.

use aurea::AureaResult;
use aurea::render::{DrawingContext, Font, FontWeight, Rect};

use super::Shell;
use super::draw::{self, Area, color};
use super::lang::Text;
use crate::app::{Snapshot, TabSnapshot, WorkspaceSnapshot};
use crate::browser::{LoadState, TabId, WorkspaceId};

pub const SIDEBAR: f32 = 232.0;
const TOOLBAR: f32 = 46.0;
const BUTTON: f32 = 32.0;
const ROW: f32 = 34.0;
const WORKSPACES_TOP: f32 = 40.0;
const CHIP: f32 = 28.0;
const NEW_TAB_TOP: f32 = 76.0;
const ROWS_TOP: f32 = 118.0;
const CLOSE: f32 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Back,
    Forward,
    Reload,
    Omnibox,
    NewTab,
    Tab(TabId),
    CloseTab(TabId),
    Workspace(WorkspaceId),
    NewWorkspace,
    Profile,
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

pub fn hit_test(size: (f32, f32), snapshot: &Snapshot, point: (f32, f32)) -> Option<Hit> {
    let l = layout(size, false);
    let fixed = [
        (l.back, Hit::Back),
        (l.forward, Hit::Forward),
        (l.reload, Hit::Reload),
        (l.omnibox, Hit::Omnibox),
        (l.new_tab, Hit::NewTab),
    ];
    if let Some((_, hit)) = fixed.into_iter().find(|(a, _)| a.contains(point)) {
        return Some(hit);
    }
    if profile_area().contains(point) {
        return Some(Hit::Profile);
    }
    let workspaces = snapshot.workspaces.len();
    if let Some(i) = (0..workspaces).find(|&i| chip(i).contains(point)) {
        return Some(Hit::Workspace(snapshot.workspaces[i].id));
    }
    if chip(workspaces).contains(point) {
        return Some(Hit::NewWorkspace);
    }
    snapshot.tabs.iter().enumerate().find_map(|(i, tab)| {
        let r = row(i);
        if close_button(r).contains(point) {
            Some(Hit::CloseTab(tab.id))
        } else if r.contains(point) {
            Some(Hit::Tab(tab.id))
        } else {
            None
        }
    })
}

pub fn draw(ctx: &mut dyn DrawingContext, shell: &mut Shell) -> AureaResult<()> {
    let size = (ctx.width() as f32, ctx.height() as f32);
    shell.size = size;
    let l = layout(size, shell.console_open);
    shell.sync_viewport(l.page);
    let snapshot = shell.controller.snapshot();
    let family = shell.lang.font_family();
    let ui = Font::new(family, 13.0);
    let hovered = hit_test(size, &snapshot, shell.mouse);

    sidebar(ctx, &l, &snapshot, shell, hovered, &ui)?;
    shell.ime_area = toolbar(ctx, &l, &snapshot, shell, hovered, &ui)?;
    page(ctx, l.page, &snapshot, shell)?;
    if let Some(area) = l.console {
        console(ctx, area, &snapshot, shell, &ui)?;
    }
    if let Some(menu) = &shell.menu {
        menu.draw(ctx, size, shell.mouse, &ui)?;
    }
    Ok(())
}

fn sidebar(
    ctx: &mut dyn DrawingContext,
    l: &Layout,
    snapshot: &Snapshot,
    shell: &Shell,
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
    if hovered == Some(Hit::Profile) {
        draw::fill(ctx, profile, color::HOVER)?;
    }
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
        if current {
            draw::fill(ctx, c, color::SELECTED)?;
            draw::outline(ctx, c, 2.0, color::ACCENT)?;
        } else if hovered == Some(Hit::Workspace(workspace.id)) {
            draw::fill(ctx, c, color::HOVER)?;
        }
        let tint = if current { color::TEXT } else { color::DIM };
        draw::centred(ctx, &chip_text(workspace, i), c, ui, tint)?;
        // Whose profile the workspace browses with.
        let dot = Area::new(c.right() - 7.0, c.bottom() - 7.0, 5.0, 5.0);
        draw::fill(ctx, dot, draw::profile_color(workspace.profile))?;
    }
    let add = chip(snapshot.workspaces.len());
    if add.right() <= l.sidebar.right() {
        if hovered == Some(Hit::NewWorkspace) {
            draw::fill(ctx, add, color::HOVER)?;
        }
        draw::centred(ctx, "+", add, ui, color::DIM)?;
    }

    if hovered == Some(Hit::NewTab) {
        draw::fill(ctx, l.new_tab, color::HOVER)?;
    }
    let plus = Area::new(l.new_tab.x + 10.0, l.new_tab.y, 16.0, l.new_tab.h);
    draw::centred(ctx, "+", plus, ui, color::TEXT)?;
    let text = Area::new(
        plus.right() + 8.0,
        l.new_tab.y,
        l.new_tab.w - 40.0,
        l.new_tab.h,
    );
    draw::label(ctx, shell.lang.text(Text::NewTab), text, ui, color::TEXT)?;

    for (i, tab) in snapshot.tabs.iter().enumerate() {
        let r = row(i);
        if r.y > l.sidebar.bottom() {
            break;
        }
        let selected = snapshot.selected == Some(tab.id);
        let hot = matches!(hovered, Some(Hit::Tab(id) | Hit::CloseTab(id)) if id == tab.id);
        if selected {
            draw::fill(ctx, r, color::SELECTED)?;
            draw::outline(ctx, r, 1.0, color::BORDER)?;
        } else if hot {
            draw::fill(ctx, r, color::HOVER)?;
        }
        let dot = if tab.state == LoadState::Loading {
            color::ACCENT
        } else {
            color::FAINT
        };
        draw::fill(
            ctx,
            Area::new(r.x + 12.0, r.y + r.h / 2.0 - 3.0, 6.0, 6.0),
            dot,
        )?;
        let text_w = r.w - 30.0 - if selected || hot { CLOSE + 4.0 } else { 0.0 };
        let label = Area::new(r.x + 26.0, r.y, text_w, r.h);
        draw::label(ctx, &tab_label(shell, tab), label, ui, color::TEXT)?;
        if selected || hot {
            let close = close_button(r);
            if hovered == Some(Hit::CloseTab(tab.id)) {
                draw::fill(ctx, close, color::HOVER)?;
            }
            draw::centred(ctx, "×", close, ui, color::DIM)?;
        }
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
    shell: &Shell,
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
    button(
        ctx,
        l.back,
        "←",
        can_back,
        hovered == Some(Hit::Back),
        &arrows,
    )?;
    button(
        ctx,
        l.forward,
        "→",
        can_forward,
        hovered == Some(Hit::Forward),
        &arrows,
    )?;
    let reload = if loading { "×" } else { "↻" };
    let can_reload = tab.is_some_and(|t| t.state != LoadState::Internal);
    button(
        ctx,
        l.reload,
        reload,
        can_reload,
        hovered == Some(Hit::Reload),
        &arrows,
    )?;

    let field = l.omnibox;
    draw::fill(ctx, field, color::FIELD)?;
    if shell.editing {
        draw::outline(ctx, field, 2.0, color::ACCENT)?;
    } else {
        draw::outline(ctx, field, 1.0, color::BORDER)?;
    }
    let inner = Area::new(field.x + 12.0, field.y, field.w - 24.0, field.h);
    if shell.editing {
        return omnibox_editing(ctx, field, inner, shell, ui).map(Some);
    }
    let shown = tab
        .filter(|t| t.state != LoadState::Internal)
        .map(|t| t.url.clone())
        .unwrap_or_default();
    if shown.is_empty() {
        let hint = shell.lang.text(Text::OmniboxPlaceholder);
        draw::label(ctx, hint, inner, ui, color::FAINT)?;
    } else {
        draw::label(ctx, &shown, inner, ui, color::TEXT)?;
    }
    Ok(None)
}

/// The omnibox while typing: text, the input method's composition
/// underlined after it, and the caret. Returns the caret area.
fn omnibox_editing(
    ctx: &mut dyn DrawingContext,
    field: Area,
    inner: Area,
    shell: &Shell,
    ui: &Font,
) -> AureaResult<Rect> {
    let typed_w = ctx.measure_text(&shell.omnibox, ui)?.width;
    let composing_w = ctx.measure_text(&shell.preedit, ui)?.width;
    let line = Area::new(inner.x, field.y + 7.0, inner.w, field.h - 14.0);

    let selected_all = shell.replace_on_type && !shell.omnibox.is_empty();
    if selected_all {
        let band = Area::new(inner.x - 2.0, line.y, typed_w.min(inner.w) + 4.0, line.h);
        draw::fill(ctx, band, aurea::render::Color::rgb(200, 218, 250))?;
    }
    if shell.omnibox.is_empty() && shell.preedit.is_empty() {
        let hint = shell.lang.text(Text::OmniboxPlaceholder);
        draw::label(ctx, hint, inner, ui, color::FAINT)?;
    } else {
        let text = format!("{}{}", shell.omnibox, shell.preedit);
        draw::label(ctx, &text, inner, ui, color::TEXT)?;
    }
    if !shell.preedit.is_empty() {
        let x = inner.x + typed_w;
        let underline = Area::new(
            x,
            line.bottom() - 2.0,
            composing_w.min(inner.right() - x),
            2.0,
        );
        draw::fill(ctx, underline, color::TEXT)?;
    }
    let caret_x = (inner.x + typed_w + composing_w).min(inner.right());
    draw::fill(ctx, Area::new(caret_x, line.y, 1.0, line.h), color::TEXT)?;
    Ok(Rect::new(caret_x, line.y, 1.0, line.h))
}

fn button(
    ctx: &mut dyn DrawingContext,
    a: Area,
    glyph: &str,
    enabled: bool,
    hot: bool,
    font: &Font,
) -> AureaResult<()> {
    if enabled && hot {
        draw::fill(ctx, a, color::HOVER)?;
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
