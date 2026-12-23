//! The one-line layout: no sidebar. The tabs sit in the top line after the
//! navigation buttons, and the selected tab is wide enough to hold the address.
//! When the tabs do not fit, the others shrink to icons, and then the line scrolls.
//! The new tab button, the zoom indicator and the downloads button stay in place
//! at the right end of the line, before the menu button.

use aurea::AureaResult;
use aurea::render::{DrawingContext, Font, FontWeight};

use super::draw::{self, Area, FOCUS_RING, RADIUS, Theme};
use super::icons::{self, Icon};
use super::view::{self, Hit, TOOLBAR};
use super::Shell;
use crate::app::Snapshot;
use crate::browser::LoadState;

/// The selected tab's width, when there is room for it.
pub const SELECTED: f32 = 380.0;
/// The narrowest a tab gets: its icon only.
const MIN_TAB: f32 = 36.0;
/// The widest an unselected tab gets.
const MAX_TAB: f32 = 200.0;
/// Below this width a tab shows its icon and no title.
const TITLE_MIN: f32 = 96.0;
const TAB_H: f32 = 36.0;
const GAP: f32 = 2.0;
/// The "new tab" button, the downloads button and the zoom indicator.
const NEW_TAB: f32 = 36.0;
const DOWNLOADS: f32 = 36.0;
const ZOOM_W: f32 = 56.0;
/// Space between the controls at the right end of the line.
const SLOT_GAP: f32 = 4.0;

/// Whether the window uses the one-line layout. The sidebar's width is zero then.
pub fn active(sidebar: f32) -> bool {
    sidebar == 0.0 && !super::dock::active()
}

/// The right edge of the controls: just left of the menu button.
fn controls_right(size: (f32, f32)) -> f32 {
    view::layout(size, crate::ui::dock::Shown::default(), 0.0).menu.x - 8.0
}

/// The downloads button, at the far right of the controls.
pub fn downloads_area(size: (f32, f32)) -> Area {
    let right = controls_right(size);
    Area::new(right - DOWNLOADS, (TOOLBAR - TAB_H) / 2.0, DOWNLOADS, TAB_H)
}

/// The zoom indicator: left of the downloads button. Its space is kept even at 100%.
pub fn zoom_area(size: (f32, f32)) -> Area {
    let d = downloads_area(size);
    Area::new(d.x - SLOT_GAP - ZOOM_W, d.y, ZOOM_W, d.h)
}

/// The new tab button: left of the zoom indicator, fixed at the end of the strip.
pub fn new_tab_area(size: (f32, f32)) -> Area {
    let z = zoom_area(size);
    Area::new(z.x - SLOT_GAP - NEW_TAB, z.y, NEW_TAB, z.h)
}

/// The strip of tabs: between the navigation buttons and the new tab button.
fn region(size: (f32, f32)) -> Area {
    let l = view::layout(size, crate::ui::dock::Shown::default(), 0.0);
    let x = l.reload.right() + 8.0;
    let right = new_tab_area(size).x - SLOT_GAP;
    Area::new(x, (TOOLBAR - TAB_H) / 2.0, (right - x).max(0.0), TAB_H)
}

/// Widths of `count` tabs, the selected one (if any) among them, in `avail` pixels,
/// before any scrolling. Returns the width of each tab in order.
fn widths(count: usize, selected: Option<usize>, avail: f32) -> Vec<f32> {
    if count == 0 {
        return Vec::new();
    }
    let budget = (avail - GAP * count as f32).max(0.0);
    let others = count - usize::from(selected.is_some());
    let sel_w = match selected {
        Some(_) => SELECTED.min(budget),
        None => 0.0,
    };
    let rest = budget - sel_w;
    let each = if others == 0 { 0.0 } else { (rest / others as f32).clamp(MIN_TAB, MAX_TAB) };
    (0..count)
        .map(|i| if Some(i) == selected { sel_w } else { each })
        .collect()
}

/// The full width of the tabs, from the start of the strip.
fn content_width(size: (f32, f32), count: usize, selected: Option<usize>) -> f32 {
    widths(count, selected, region(size).w).iter().sum::<f32>() + GAP * count as f32
}

/// How far the strip can scroll for these tabs in a window of `size`.
pub fn max_scroll(size: (f32, f32), count: usize, selected: Option<usize>) -> f32 {
    (content_width(size, count, selected) - region(size).w).max(0.0)
}

/// Where each tab sits in the strip when scrolled by `scroll`. The new tab
/// button does not scroll.
pub fn tab_areas(size: (f32, f32), count: usize, selected: Option<usize>, scroll: f32) -> Vec<Area> {
    let r = region(size);
    let mut x = r.x - scroll;
    let mut areas = Vec::with_capacity(count);
    for w in widths(count, selected, r.w) {
        areas.push(Area::new(x, r.y, w, r.h));
        x += w + GAP;
    }
    areas
}

/// The tab a drop at `x` lands on: the number of tabs whose middle is left of `x`.
pub fn drop_index(size: (f32, f32), count: usize, selected: Option<usize>, scroll: f32, x: f32) -> usize {
    tab_areas(size, count, selected, scroll)
        .iter()
        .filter(|a| a.x + a.w / 2.0 < x)
        .count()
        .min(count.saturating_sub(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drop_lands_by_the_middle_of_the_tab_under_it() {
        let size = (1280.0, 820.0);
        let areas = tab_areas(size, 3, None, 0.0);
        let mid = |i: usize| areas[i].x + areas[i].w / 2.0;
        assert_eq!(drop_index(size, 3, None, 0.0, mid(0) - 1.0), 0);
        assert_eq!(drop_index(size, 3, None, 0.0, mid(1) + 1.0), 2);
        assert_eq!(drop_index(size, 3, None, 0.0, 10_000.0), 2);
    }

    #[test]
    fn the_controls_sit_right_of_the_strip_in_order() {
        let size = (1280.0, 820.0);
        let new_tab = new_tab_area(size);
        assert!(region(size).right() <= new_tab.x);
        assert!(new_tab.right() <= zoom_area(size).x);
        assert!(zoom_area(size).right() <= downloads_area(size).x);
        assert!(downloads_area(size).right() <= view::layout(size, crate::ui::dock::Shown::default(), 0.0).menu.x);
    }
}

/// The hit regions of the line, clipped to the strip.
pub fn hits(size: (f32, f32), snapshot: &Snapshot, scroll: f32, zoomed: bool, downloads: bool) -> Vec<(Area, Hit)> {
    let selected = snapshot.selected.and_then(|id| snapshot.tabs.iter().position(|t| t.id == id));
    let areas = tab_areas(size, snapshot.tabs.len(), selected, scroll);
    let strip = region(size);
    let mut out = Vec::new();
    for (i, (tab, area)) in snapshot.tabs.iter().zip(&areas).enumerate() {
        let visible = area.clipped(strip);
        if visible.w <= 0.0 {
            continue;
        }
        if Some(i) == selected {
            // The address: the close button is the only other control on the selected tab.
            let close = close_area(*area);
            out.push((close.clipped(strip), Hit::CloseTab(tab.id)));
            out.push((Area::new(visible.x, visible.y, (visible.w - close.w - 8.0).max(0.0), visible.h), Hit::Omnibox));
        } else {
            out.push((close_area(*area).clipped(strip), Hit::CloseTab(tab.id)));
            out.push((visible, Hit::Tab(tab.id)));
        }
    }
    out.push((new_tab_area(size), Hit::NewTab));
    if zoomed {
        out.push((zoom_area(size), Hit::Zoom));
    }
    if downloads {
        out.push((downloads_area(size), Hit::Downloads));
    }
    out
}

/// The close button at the right end of a tab.
fn close_area(tab: Area) -> Area {
    Area::new(tab.right() - 24.0 - 4.0, tab.y + (tab.h - 24.0) / 2.0, 24.0, 24.0)
}

/// The scroll that brings the selected tab fully into view, if it is not already.
pub fn reveal(size: (f32, f32), count: usize, selected: Option<usize>, scroll: f32) -> f32 {
    let Some(i) = selected else { return scroll };
    let areas = tab_areas(size, count, Some(i), 0.0);
    let strip = region(size);
    let tab = areas[i];
    if tab.x < strip.x + scroll {
        (tab.x - strip.x).max(0.0)
    } else if tab.right() > strip.right() + scroll {
        (tab.right() - strip.right()).max(0.0)
    } else {
        scroll
    }
}

/// The tab strip and the controls at its right end. A tab being dragged is
/// drawn lifted, under the pointer.
pub fn draw(
    ctx: &mut dyn DrawingContext,
    size: (f32, f32),
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let selected = snapshot.selected.and_then(|id| snapshot.tabs.iter().position(|t| t.id == id));
    let areas = tab_areas(size, snapshot.tabs.len(), selected, shell.tab_scroll);
    let strip = region(size);
    let dragging = shell.tab_press.filter(|p| p.active).map(|p| p.tab);
    ctx.save()?;
    ctx.clip_rect(strip.rect())?;
    let result = (|| -> AureaResult<()> {
        for (tab, area) in snapshot.tabs.iter().zip(&areas) {
            // An icon tab at the edge of a scrolled strip shows whole or not at all.
            let shown = area.clipped(strip).w;
            if shown <= 0.0 || (area.w < TITLE_MIN && shown < area.w - 0.5) || dragging == Some(tab.id) {
                continue;
            }
            draw_tab(ctx, *area, tab, snapshot, shell, hovered, ui, theme)?;
        }
        Ok(())
    })();
    let restored = ctx.restore();
    result?;
    restored?;
    if let Some(id) = dragging {
        if let Some(i) = snapshot.tabs.iter().position(|t| t.id == id) {
            let w = areas[i].w;
            // Lifted: under the pointer, kept inside the strip.
            let x = (shell.mouse.0 - w / 2.0).clamp(strip.x, (strip.right() - w).max(strip.x));
            let lifted = Area::new(x, areas[i].y, w, areas[i].h);
            draw::shadow(ctx, lifted, RADIUS, theme.shadow)?;
            draw::round(ctx, lifted, RADIUS, theme.raised)?;
            draw::round_outline(ctx, lifted, RADIUS, 1.0, theme.border)?;
            let tab = &snapshot.tabs[i];
            let icon = Area::new(lifted.x + 10.0, lifted.y + (lifted.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
            super::view::site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
            if w >= TITLE_MIN {
                let label = Area::new(lifted.x + 34.0, lifted.y, lifted.w - 34.0 - 30.0, lifted.h);
                draw::label(ctx, &super::view::tab_label(shell, tab), label, ui, theme.text)?;
            }
        }
    }
    draw_controls(ctx, size, shell, hovered, ui, theme)
}

fn draw_tab(
    ctx: &mut dyn DrawingContext,
    area: Area,
    tab: &crate::app::TabSnapshot,
    snapshot: &Snapshot,
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let is_selected = snapshot.selected == Some(tab.id);
    let hot = matches!(hovered, Some(Hit::Tab(id) | Hit::CloseTab(id)) if id == tab.id);
    let t = super::view::instant_hover(shell, Hit::Tab(tab.id), hot);
    if is_selected {
        draw::round(ctx, area, RADIUS, theme.raised)?;
        draw::round_outline(ctx, area, RADIUS, 1.0, theme.border)?;
    } else if t > 0.0 {
        super::view::highlight_in(ctx, area, theme.surface, t, super::view::tab_hover(theme))?;
    }
    let icon = Area::new(area.x + 10.0, area.y + (area.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
    if shell.registry.borrow().settings().show_icons || area.w < TITLE_MIN {
        super::view::site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
    }
    if is_selected {
        address(ctx, area, tab, shell, ui, theme)?;
    } else if area.w >= TITLE_MIN {
        // Unselected titles are dim, as in the sidebar.
        let label = Area::new(area.x + 34.0, area.y, area.w - 34.0 - 30.0, area.h);
        let title = super::view::tab_label(shell, tab);
        draw::label(ctx, &title, label, ui, theme.dim)?;
    }
    if is_selected || (hot && area.w >= TITLE_MIN) {
        icons::draw(ctx, close_area(area), Icon::Close, theme.dim)?;
    }
    Ok(())
}

/// The new tab button, the zoom indicator and the downloads button.
fn draw_controls(
    ctx: &mut dyn DrawingContext,
    size: (f32, f32),
    shell: &mut Shell,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let new_tab = new_tab_area(size);
    let t = super::view::instant_hover(shell, Hit::NewTab, hovered == Some(Hit::NewTab));
    if t > 0.0 {
        draw::round(ctx, new_tab, RADIUS, draw::mix(theme.surface, theme.hover, t))?;
    }
    let plus = Area::new(new_tab.x + (new_tab.w - icons::SIZE) / 2.0, new_tab.y + (new_tab.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
    icons::draw(ctx, plus, Icon::Plus, theme.dim)?;
    if shell.focus == Some(Hit::NewTab) {
        draw::round_outline(ctx, new_tab, RADIUS, FOCUS_RING, theme.accent)?;
    }

    let zoom = shell.zoom_of(shell.selected());
    if zoom != 1.0 {
        let area = zoom_area(size);
        let hover = hovered == Some(Hit::Zoom);
        draw::round(ctx, area, RADIUS, if hover { theme.hover } else { theme.field })?;
        let percent = format!("{}%", (zoom * 100.0).round());
        draw::centred(ctx, &percent, area, ui, theme.accent)?;
    }

    let (any, active) = {
        let items = shell.downloads.items();
        (!items.is_empty(), items.iter().any(|d| d.state == crate::browser::downloads::DownloadState::Active))
    };
    if any {
        let area = downloads_area(size);
        let t = super::view::instant_hover(shell, Hit::Downloads, hovered == Some(Hit::Downloads));
        if t > 0.0 {
            draw::round(ctx, area, RADIUS, draw::mix(theme.surface, theme.hover, t))?;
        }
        icons::draw(ctx, area, Icon::Download, if active { theme.accent } else { theme.dim })?;
    }
    Ok(())
}

/// The selected tab's address: a warning or lock, the host, then the path dim.
/// Nothing is drawn while the panel is typing it.
fn address(
    ctx: &mut dyn DrawingContext,
    tab_area: Area,
    tab: &crate::app::TabSnapshot,
    shell: &Shell,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let x = tab_area.x + 34.0;
    let width = tab_area.w - 34.0 - 32.0;
    let area = Area::new(x, tab_area.y, width.max(0.0), tab_area.h);
    if shell.editing {
        // The panel is open over the strip: the tab keeps its title until it closes.
        return draw::label(ctx, &super::view::tab_label(shell, tab), area, ui, theme.text);
    }
    if tab.state == LoadState::Internal {
        let hint = shell.lang.text(super::lang::Text::OmniboxPlaceholder);
        return draw::label(ctx, hint, area, ui, theme.faint);
    }
    let shown = tab.url.clone();
    let rest = shown.split_once("://").map_or(shown.as_str(), |(_, rest)| rest);
    let insecure = shown.starts_with("http://");
    let host_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (host, path) = rest.split_at(host_end);
    let bold = Font::new(shell.lang.font_family(), 13.0).weight(FontWeight::Bold);
    let host_w = ctx.measure_text(host, &bold)?.width;
    let host_w = host_w.min(area.w);
    draw::label(ctx, host, Area::new(area.x, area.y, host_w, area.h), &bold, if insecure { theme.warn } else { theme.text })?;
    if !path.is_empty() && host_w < area.w {
        draw::label(ctx, path, Area::new(area.x + host_w, area.y, area.w - host_w, area.h), ui, theme.dim)?;
    }
    Ok(())
}
