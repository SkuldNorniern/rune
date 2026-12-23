//! Drawing of the dock: the site cells and the address bar, on the window edges or as islands.

use aurea::AureaResult;
use aurea::render::{DrawingContext, Font};

use super::dock::{self, Control, SiteGroup};
use super::draw::{self, Area, RADIUS, Theme};
use super::icons::{self, Icon};
use super::view::{self, Hit};
use super::Shell;
use crate::app::Snapshot;
use crate::browser::{LoadState, TabId};

/// The corner radius of an island.
const ISLAND_RADIUS: f32 = 12.0;
/// The site icon inside its cell.
const ICON: f32 = 24.0;

/// The sites on screen, in the order they were first opened.
pub(super) fn groups(snapshot: &Snapshot) -> Vec<SiteGroup> {
    let tabs: Vec<_> = snapshot
        .tabs
        .iter()
        .map(|t| (t.id, view::host_of(&t.url).unwrap_or("")))
        .collect();
    dock::group_sites(&tabs)
}

/// The open site's page cards: the panel and, per page, its card and close button.
pub(super) struct Pages {
    pub panel: Area,
    pub cards: Vec<(TabId, Area, Area)>,
}

/// The pages of the site `host`, when its panel is open (a site with one page opens none).
pub(super) fn pages(size: (f32, f32), snapshot: &Snapshot, host: Option<&str>) -> Option<Pages> {
    let host = host?;
    let st = dock::state()?;
    let (frame, controls) = dock::controls(size)?;
    let groups = groups(snapshot);
    let index = groups.iter().position(|g| g.host == host)?;
    let group = &groups[index];
    if group.tabs.len() < 2 {
        return None;
    }
    let cell = controls.iter().find(|(c, _)| *c == Control::Site(index)).map(|(_, a)| *a)?;
    let (panel, rects) = dock::pages_layout(size, &frame, st.settings.sites_edge, cell, group.tabs.len());
    let cards = group.tabs.iter().zip(rects).map(|(id, (card, close))| (*id, card.clipped(panel), close.clipped(panel))).collect();
    Some(Pages { panel, cards })
}

/// The page colour the joined bar and the window band take, when blending applies now.
pub(super) fn blended(shell: &Shell, size: (f32, f32)) -> Option<(u8, u8, u8)> {
    let st = dock::state()?;
    let (frame, _) = dock::controls(size)?;
    let selected = shell.controller.snapshot().selected?;
    #[cfg(feature = "celeris")]
    let colour = shell.surfaces.as_ref()?.colour(selected);
    #[cfg(not(feature = "celeris"))]
    let colour: Option<(u8, u8, u8)> = {
        let _ = selected;
        None
    };
    colour.filter(|_| dock::blends(&st, &frame))
}

/// The theme with the page colour in place of its surface, and the ink picked for it.
pub(super) fn blend_theme(theme: &Theme, colour: (u8, u8, u8)) -> Theme {
    let (r, g, b) = colour;
    let ink = dock::ink_for(colour);
    let ink = aurea::render::Color::rgb(ink.0, ink.1, ink.2);
    Theme { surface: aurea::render::Color::rgb(r, g, b), text: ink, dim: ink, faint: ink, ..*theme }
}

/// The tab a site's icon shows: the selected one when it is on the site, else its first.
fn representative(group: &SiteGroup, snapshot: &Snapshot) -> Option<usize> {
    let tab = snapshot.selected.filter(|id| group.tabs.contains(id)).or_else(|| group.tabs.first().copied())?;
    snapshot.tabs.iter().position(|t| t.id == tab)
}

/// Draws the dock in its current state (see `dock::set_state`).
pub fn draw(
    ctx: &mut dyn DrawingContext,
    size: (f32, f32),
    shell: &mut Shell,
    snapshot: &Snapshot,
    hovered: Option<Hit>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let Some(st) = dock::state() else { return Ok(()) };
    if st.hidden {
        return Ok(());
    }
    let Some((frame, controls)) = dock::controls(size) else { return Ok(()) };
    let floating = st.settings.bar_style == crate::storage::settings::BarStyle::Floating;
    let bar_vertical = dock::is_vertical(st.settings.bar_edge);
    let groups = groups(snapshot);

    // A blended bar takes the page's colour, with its text and icons picked for contrast.
    #[cfg(feature = "celeris")]
    let page = snapshot.selected.and_then(|id| shell.surfaces.as_ref()?.colour(id));
    #[cfg(not(feature = "celeris"))]
    let page: Option<(u8, u8, u8)> = None;
    let bar_theme = match page.filter(|_| dock::blends(&st, &frame)) {
        Some(colour) => blend_theme(theme, colour),
        None => *theme,
    };

    // The surfaces: one strip when fused, otherwise one per part. Islands float with a shadow.
    if floating {
        for part in if frame.fused { vec![frame.bar] } else { vec![frame.sites, frame.bar] } {
            draw::shadow(ctx, part, ISLAND_RADIUS, theme.shadow)?;
            draw::round(ctx, part, ISLAND_RADIUS, theme.surface)?;
            draw::round_outline(ctx, part, ISLAND_RADIUS, 1.0, theme.border)?;
        }
    } else {
        // A blended bar takes the page's colour; the theme's surface when the page gives none.
        draw::fill(ctx, frame.bar, bar_theme.surface)?;
        if !frame.fused {
            draw::fill(ctx, frame.sites, theme.surface)?;
        }
    }
    if floating && st.captions > 0.0 {
        draw::shadow(ctx, frame.caption, ISLAND_RADIUS, theme.shadow)?;
        draw::round(ctx, frame.caption, ISLAND_RADIUS, theme.surface)?;
        draw::round_outline(ctx, frame.caption, ISLAND_RADIUS, 1.0, theme.border)?;
    }

    let small = Font::new(shell.lang.font_family(), 10.0).weight(aurea::render::FontWeight::Bold);
    let open = pages(size, snapshot, shell.open_site.as_deref());
    if let Some(open) = &open {
        draw::shadow(ctx, open.panel, ISLAND_RADIUS, theme.shadow)?;
        draw::round(ctx, open.panel, ISLAND_RADIUS, theme.surface)?;
        draw::round_outline(ctx, open.panel, ISLAND_RADIUS, 1.0, theme.border)?;
        let vertical = dock::is_vertical(st.settings.sites_edge);
        for &(id, card, close) in &open.cards {
            let Some(tab) = snapshot.tabs.iter().find(|t| t.id == id) else { continue };
            let picked = snapshot.selected == Some(id);
            let hot = hovered == Some(Hit::SitePage(id));
            draw::round(ctx, card, RADIUS, if hot { theme.hover } else { theme.page })?;
            if picked {
                draw::round_outline(ctx, card, RADIUS, 2.0, theme.accent)?;
            }
            let font = Font::new(shell.lang.font_family(), 12.0);
            let (text_area, text_color) = if vertical {
                (Area::new(card.x + 10.0, card.y, card.w - 40.0, card.h), if picked { theme.text } else { theme.dim })
            } else {
                (Area::new(card.x + 10.0, card.bottom() - 26.0, card.w - 20.0, 20.0), if picked { theme.text } else { theme.dim })
            };
            draw::label(ctx, tab.label(), text_area, &font, text_color)?;
            let close_hot = hovered == Some(Hit::CloseTab(id));
            if close_hot {
                draw::round(ctx, close, RADIUS, theme.pressed)?;
            }
            icons::draw(ctx, centred(close, icons::SIZE), Icon::Close, theme.dim)?;
        }
    }
    let tab = snapshot.selected_tab();
    for (control, area) in controls {
        let hit = match control {
            Control::Back => Some(Hit::Back),
            Control::Forward => Some(Hit::Forward),
            Control::Reload => Some(Hit::Reload),
            Control::Address => Some(Hit::Omnibox),
            Control::Menu => Some(Hit::Menu),
            Control::Downloads => Some(Hit::Downloads),
            Control::Plus => Some(Hit::NewTab),
            Control::Sites => None,
            Control::Site(i) => Some(Hit::Site(i)),
        };
        let t = hit.map_or(0.0, |h| view::instant_hover(shell, h, hovered == Some(h)));
        match control {
            Control::Back => view::button(ctx, area, Icon::Back, tab.is_some_and(|t| t.can_go_back), t, &bar_theme)?,
            Control::Forward => view::button(ctx, area, Icon::Forward, tab.is_some_and(|t| t.can_go_forward), t, &bar_theme)?,
            Control::Reload => {
                let loading = tab.is_some_and(|t| t.state == LoadState::Loading);
                let icon = if loading { Icon::Stop } else { Icon::Reload };
                let can = tab.is_some_and(|t| t.state != LoadState::Internal);
                view::button(ctx, area, icon, can, t, &bar_theme)?;
            }
            Control::Menu => view::button(ctx, area, Icon::Menu, true, t, &bar_theme)?,
            Control::Downloads => view::button(ctx, area, Icon::Download, true, t, &bar_theme)?,
            Control::Plus => {
                if t > 0.0 {
                    draw::round(ctx, area, RADIUS, draw::mix(bar_theme.surface, bar_theme.pressed, t))?;
                }
                icons::draw(ctx, centred(area, icons::SIZE), Icon::Plus, bar_theme.dim)?;
            }
            Control::Address if bar_vertical => {
                if t > 0.0 {
                    draw::round(ctx, area, RADIUS, draw::mix(bar_theme.surface, bar_theme.pressed, t))?;
                }
                icons::draw(ctx, centred(area, icons::SIZE), Icon::Search, bar_theme.dim)?;
            }
            Control::Address => {
                draw::round(ctx, area, 6.0, bar_theme.page)?;
                let glyph = Area::new(area.x + 10.0, area.y + (area.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
                icons::draw(ctx, glyph, Icon::Lock, bar_theme.dim)?;
                let text = tab.map(|t| t.url.as_str()).unwrap_or("");
                let text_area = Area::new(area.x + 34.0, area.y, (area.w - 44.0).max(0.0), area.h);
                draw::label(ctx, text.trim_start_matches("https://").trim_start_matches("http://"), text_area, ui, bar_theme.text)?;
            }
            Control::Sites => {}
            Control::Site(i) => {
                let Some(group) = groups.get(i) else { continue };
                if t > 0.0 {
                    draw::round(ctx, area, RADIUS, draw::mix(bar_theme.surface, bar_theme.hover, t))?;
                }
                let icon = Area::new(area.x + (area.w - ICON) / 2.0, area.y + (area.h - ICON) / 2.0, ICON, ICON);
                match representative(group, snapshot) {
                    Some(index) => {
                        let tab = &snapshot.tabs[index];
                        view::site_icon(ctx, icon, tab, snapshot.profile, shell, &bar_theme)?;
                    }
                    None => icons::draw(ctx, icon, Icon::Globe, bar_theme.dim)?,
                }
                if group.tabs.len() > 1 {
                    let badge = Area::new(area.right() - 16.0, area.bottom() - 14.0, 16.0, 14.0);
                    draw::round(ctx, badge, 4.0, bar_theme.field)?;
                    draw::centred(ctx, &group.tabs.len().to_string(), badge, &small, bar_theme.dim)?;
                }
                if snapshot.selected.is_some_and(|id| group.tabs.contains(&id)) {
                    // The accent mark sits on the sites' edge of the strip.
                    let mark = match st.settings.sites_edge {
                        crate::storage::settings::Edge::Left => Area::new(frame.sites.x, area.y + 8.0, 3.0, area.h - 16.0),
                        crate::storage::settings::Edge::Right => Area::new(frame.sites.right() - 3.0, area.y + 8.0, 3.0, area.h - 16.0),
                        crate::storage::settings::Edge::Top => Area::new(area.x + 9.0, frame.sites.y, area.w - 18.0, 3.0),
                        crate::storage::settings::Edge::Bottom => Area::new(area.x + 9.0, frame.sites.bottom() - 3.0, area.w - 18.0, 3.0),
                    };
                    draw::round(ctx, mark, 1.5, bar_theme.accent)?;
                }
            }
        }
    }
    Ok(())
}

/// A square of `side` centred in `a`.
fn centred(a: Area, side: f32) -> Area {
    Area::new(a.x + (a.w - side) / 2.0, a.y + (a.h - side) / 2.0, side, side)
}
