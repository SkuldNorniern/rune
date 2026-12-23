//! The one-line layout: no sidebar. The tabs sit in the top line after the
//! navigation buttons, and the selected tab is wide enough to hold the address.
//! When the tabs do not fit, the others shrink to icons, and then the line scrolls.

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
/// The "new tab" button at the end of the line.
const NEW_TAB: f32 = 36.0;

/// Whether the window uses the one-line layout. The sidebar's width is zero then.
pub fn active(sidebar: f32) -> bool {
    sidebar == 0.0
}

/// The strip of tabs: between the navigation buttons and the menu.
fn region(size: (f32, f32)) -> Area {
    let l = view::layout(size, false, 0.0);
    let x = l.reload.right() + 8.0;
    let right = l.menu.x - 8.0;
    Area::new(x, (TOOLBAR - TAB_H) / 2.0, (right - x).max(0.0), TAB_H)
}

/// Widths of `count` tabs, the selected one (if any) among them, in `avail` pixels,
/// before any scrolling. Returns the width of each tab in order.
fn widths(count: usize, selected: Option<usize>, avail: f32) -> Vec<f32> {
    if count == 0 {
        return Vec::new();
    }
    let budget = (avail - NEW_TAB - GAP * count as f32).max(0.0);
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

/// The full width of the tabs and the new tab button, from the start of the strip.
fn content_width(size: (f32, f32), count: usize, selected: Option<usize>) -> f32 {
    widths(count, selected, region(size).w).iter().sum::<f32>() + GAP * count as f32 + NEW_TAB
}

/// How far the strip can scroll for these tabs in a window of `size`.
pub fn max_scroll(size: (f32, f32), count: usize, selected: Option<usize>) -> f32 {
    (content_width(size, count, selected) - region(size).w).max(0.0)
}

/// Where each tab sits in the strip when scrolled by `scroll`, and where the new tab button is.
pub fn tab_areas(size: (f32, f32), count: usize, selected: Option<usize>, scroll: f32) -> (Vec<Area>, Area) {
    let r = region(size);
    let mut x = r.x - scroll;
    let mut areas = Vec::with_capacity(count);
    for w in widths(count, selected, r.w) {
        areas.push(Area::new(x, r.y, w, r.h));
        x += w + GAP;
    }
    (areas, Area::new(x, r.y, NEW_TAB, r.h))
}

/// The hit regions of the line, clipped to the strip.
pub fn hits(size: (f32, f32), snapshot: &Snapshot, scroll: f32) -> Vec<(Area, Hit)> {
    let selected = snapshot.selected.and_then(|id| snapshot.tabs.iter().position(|t| t.id == id));
    let (areas, new_tab) = tab_areas(size, snapshot.tabs.len(), selected, scroll);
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
    if new_tab.clipped(strip).w > 0.0 {
        out.push((new_tab.clipped(strip), Hit::NewTab));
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
    let (areas, _) = tab_areas(size, count, Some(i), 0.0);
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

/// The tab strip: the tabs with their icons and titles, the address on the selected
/// one, and the new tab button.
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
    let (areas, new_tab) = tab_areas(size, snapshot.tabs.len(), selected, shell.tab_scroll);
    let strip = region(size);
    ctx.save()?;
    ctx.clip_rect(strip.rect())?;
    let result = (|| -> AureaResult<()> {
        for (i, (tab, area)) in snapshot.tabs.iter().zip(&areas).enumerate() {
            if area.clipped(strip).w <= 0.0 {
                continue;
            }
            let is_selected = Some(i) == selected;
            let hot = matches!(hovered, Some(Hit::Tab(id) | Hit::CloseTab(id)) if id == tab.id);
            let t = shell.anim.to(super::view::Anim::Hover(Hit::Tab(tab.id)), if hot { 1.0 } else { 0.0 });
            if is_selected {
                draw::round(ctx, *area, RADIUS, theme.raised)?;
                draw::round_outline(ctx, *area, RADIUS, 1.0, theme.border)?;
            } else if t > 0.0 {
                draw::round(ctx, *area, RADIUS, draw::mix(theme.surface, theme.hover, t))?;
            }
            let icon = Area::new(area.x + 10.0, area.y + (area.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
            if shell.registry.borrow().settings().show_icons || area.w < TITLE_MIN {
                super::view::site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
            }
            if is_selected {
                address(ctx, *area, tab, shell, ui, theme)?;
            } else if area.w >= TITLE_MIN {
                let label = Area::new(area.x + 34.0, area.y, area.w - 34.0 - 30.0, area.h);
                let title = super::view::tab_label(shell, tab);
                draw::label(ctx, &title, label, ui, theme.text)?;
            }
            if is_selected || (hot && area.w >= TITLE_MIN) {
                let close = close_area(*area);

                icons::draw(ctx, close, Icon::Close, theme.dim)?;
            }
        }
        Ok(())
    })();
    let restored = ctx.restore();
    result?;
    restored?;
    let plus = Area::new(new_tab.x + (new_tab.w - icons::SIZE) / 2.0, new_tab.y + (new_tab.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
    if new_tab.clipped(strip).w > 0.0 {
        let t = shell.anim.to(super::view::Anim::Hover(Hit::NewTab), if hovered == Some(Hit::NewTab) { 1.0 } else { 0.0 });
        if t > 0.0 {
            draw::round(ctx, new_tab, RADIUS, draw::mix(theme.surface, theme.hover, t))?;
        }
        icons::draw(ctx, plus, Icon::Plus, theme.dim)?;
    }
    if shell.focus == Some(Hit::NewTab) {
        draw::round_outline(ctx, new_tab, RADIUS, FOCUS_RING, theme.accent)?;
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
    if shell.editing {
        return Ok(());
    }
    let x = tab_area.x + 34.0;
    let width = tab_area.w - 34.0 - 32.0;
    let area = Area::new(x, tab_area.y, width.max(0.0), tab_area.h);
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
    let y = area.y + (area.h - ui.size) / 2.0;
    let host_w = host_w.min(area.w);
    draw::label(ctx, host, Area::new(area.x, area.y, host_w, area.h), &bold, if insecure { theme.warn } else { theme.text })?;
    if !path.is_empty() && host_w < area.w {
        draw::label(ctx, path, Area::new(area.x + host_w, area.y, area.w - host_w, area.h), ui, theme.dim)?;
    }
    Ok(())
}
