//! Drawing of the dock: the site cells and the address bar, on the window edges or as islands.

use std::rc::Rc;
use std::sync::Arc;

use aurea::AureaResult;
use aurea::render::{CpuRasterizer, DrawingContext, Font, Image, Renderer};

use super::dock::{self, Control, SiteGroup};
use super::draw::{self, Area, RADIUS, Theme};
use super::icons::{self, Icon};
use super::lang::Text;
use super::view::{self, Hit};
use super::Shell;
use crate::app::Snapshot;
use crate::browser::{LoadState, TabId};

/// The corner radius of an island.
pub(super) const ISLAND_RADIUS: f32 = 12.0;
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
    /// How far the pages scroll; zero when they all fit.
    pub max: f32,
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
    let (panel, rects) = dock::pages_layout(&frame, st.settings.sites_edge, cell, group.tabs.len(), st.page_scroll);
    let cards = group.tabs.iter().zip(rects).map(|(id, (card, close))| (*id, card.clipped(panel), close.clipped(panel))).collect();
    let max = dock::max_page_scroll(frame.room, st.settings.sites_edge, group.tabs.len());
    Some(Pages { panel, cards, max })
}

/// A page card's picture: the page's last frame painted small, kept with the frame it came from.
#[cfg(feature = "celeris")]
pub struct Thumb {
    pub frame: Arc<celeris::rendering::DisplayList>,
    pub size: (u32, u32),
    pub image: Rc<Image>,
}

/// The largest page picture a card shows.
const THUMB_MAX: (u32, u32) = (192, 108);

/// The picture of `tab`'s page for a card of `size`, painted from its latest frame. Re-painted
/// only when the frame or the size changes.
#[cfg(feature = "celeris")]
fn thumbnail(shell: &mut Shell, tab: TabId, size: (u32, u32), page: Area) -> Option<Rc<Image>> {
    let surfaces = shell.surfaces.as_ref()?;
    let frame = surfaces.frame(tab)?;
    if let Some(thumb) = shell.thumbs.get(&tab)
        && Arc::ptr_eq(&thumb.frame, &frame)
        && thumb.size == size
    {
        return Some(thumb.image.clone());
    }
    let scroll = surfaces.scroll(tab).unwrap_or(0.0);
    let images = surfaces.images(tab);
    let family = shell.lang.font_family();
    let scale = (size.0 as f32 / page.w).max(size.1 as f32 / page.h);
    let area = Area::new(0.0, 0.0, page.w, page.h);
    let mut raster = CpuRasterizer::with_size(size);
    {
        let mut ctx = raster.begin_frame().ok()?;
        ctx.scale(scale, scale).ok()?;
        super::page::paint(ctx.as_mut(), area, area, &frame, images.as_deref(), None, scroll, family).ok()?;
    }
    raster.end_frame().ok()?;
    let rgba: Vec<u8> = raster
        .pixels()
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255])
        .collect();
    let image = Rc::new(Image::new((size.0, size.1), rgba));
    shell.thumbs.insert(tab, Thumb { frame, size, image: image.clone() });
    Some(image)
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
    let surface = aurea::render::Color::rgb(r, g, b);
    // Fields and hovered buttons are the page's colour with a little ink in it, so a dark theme puts
    // no black field on a white bar.
    let toned = |ink_share: f32| draw::mix(surface, ink, ink_share);
    let is_dark = ink.r > 127;
    Theme {
        surface,
        field: toned(0.07),
        hover: toned(0.11),
        pressed: toned(0.16),
        border: toned(0.15),
        text: ink,
        dim: ink,
        faint: ink,
        // The accent mark keeps its colour only where it reads on the blend; else it turns to ink.
        accent: draw::mark_on(theme.accent, surface),
        ..Theme::of(is_dark)
    }
}

#[test]
fn a_dark_theme_puts_no_dark_field_on_a_light_bar() {
    let light = |c: aurea::render::Color| u32::from(c.r) + u32::from(c.g) + u32::from(c.b) > 382;
    let bar = blend_theme(&Theme::DARK, (248, 249, 250));
    assert!(light(bar.field) && light(bar.hover) && !light(bar.text) && !bar.is_dark);
    let bar = blend_theme(&Theme::LIGHT, (20, 20, 24));
    assert!(!light(bar.field) && !light(bar.hover) && light(bar.text) && bar.is_dark);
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
    let Some((frame, controls)) = dock::controls(size) else { return Ok(()) };
    let floats = |style| style == crate::storage::settings::BarStyle::Floating;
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
    // A blended bar takes the page's colour; the theme's surface when the page gives none.
    for (part, floating, fill) in [(frame.sites, floats(st.settings.sites_style), theme.surface), (frame.bar, floats(st.settings.bar_style), bar_theme.surface)] {
        if part.w <= 0.0 || part.h <= 0.0 || (frame.fused && part == frame.sites && fill != bar_theme.surface) {
            continue;
        }
        if floating {
            draw::shadow(ctx, part, ISLAND_RADIUS, theme.shadow)?;
            draw::round(ctx, part, ISLAND_RADIUS, theme.surface)?;
            draw::round_outline(ctx, part, ISLAND_RADIUS, 1.0, theme.border)?;
        } else {
            draw::fill(ctx, part, fill)?;
        }
    }
    if dock::floating_island() && st.captions > 0.0 {
        // The island fades in with the window buttons it holds, so an idle window shows none.
        let shown = super::view::caption_shown(shell);
        if shown > 0.0 {
            let fade = |c: aurea::render::Color, alpha: f32| aurea::render::Color::rgba(c.r, c.g, c.b, (alpha * shown).round() as u8);
            draw::shadow(ctx, frame.caption, ISLAND_RADIUS, fade(theme.shadow, 46.0))?;
            draw::round(ctx, frame.caption, ISLAND_RADIUS, fade(theme.surface, 255.0))?;
            draw::round_outline(ctx, frame.caption, ISLAND_RADIUS, 1.0, fade(theme.border, 255.0))?;
        }
    }

    let small = Font::new(shell.lang.font_family(), 10.0).weight(aurea::render::FontWeight::Bold);
    let open = pages(size, snapshot, shell.open_site.as_deref());
    // Pictures live only while their site's panel is open.
    #[cfg(feature = "celeris")]
    shell.thumbs.retain(|id, _| open.as_ref().is_some_and(|o| o.cards.iter().any(|(c, _, _)| c == id)));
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
            // A horizontal card shows the page's picture above its title, when pictures are on.
            #[cfg(feature = "celeris")]
            if st.settings.page_pictures && !vertical {
                let pic = Area::new(card.x + 1.0, card.y + 1.0, card.w - 2.0, card.h - 28.0);
                let size = ((pic.w.round() as u32).min(THUMB_MAX.0), (pic.h.round() as u32).min(THUMB_MAX.1));
                if let Some(image) = thumbnail(shell, id, size, frame.page) {
                    ctx.draw_image_rect(&image, pic.rect())?;
                }
            }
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
                if area.w > dock::CELL {
                    let icon = Area::new(area.x + 9.0, area.y, ICON, area.h);
                    icons::draw(ctx, centred(icon, icons::SIZE), Icon::Plus, bar_theme.dim)?;
                    draw::label(ctx, shell.lang.text(Text::NewTab), Area::new(icon.right() + 10.0, area.y, (area.w - 52.0).max(0.0), area.h), ui, theme.dim)?;
                } else {
                    icons::draw(ctx, centred(area, icons::SIZE), Icon::Plus, bar_theme.dim)?;
                }
            }
            Control::Address if bar_vertical => {
                if t > 0.0 {
                    draw::round(ctx, area, RADIUS, draw::mix(bar_theme.surface, bar_theme.pressed, t))?;
                }
                icons::draw(ctx, centred(area, icons::SIZE), Icon::Search, bar_theme.dim)?;
            }
            Control::Address => {
                // The field has its own fill, so its ink is the theme's, not the blended bar's.
                draw::round(ctx, area, 6.0, theme.page)?;
                let glyph = Area::new(area.x + 10.0, area.y + (area.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE);
                icons::draw(ctx, glyph, Icon::Lock, theme.dim)?;
                let text = tab.map(|t| t.url.as_str()).unwrap_or("");
                let text_area = Area::new(area.x + 34.0, area.y, (area.w - 44.0).max(0.0), area.h);
                draw::label(ctx, text.trim_start_matches("https://").trim_start_matches("http://"), text_area, ui, theme.text)?;
            }
            Control::Sites => {}
            Control::Site(i) => {
                let Some(group) = groups.get(i) else { continue };
                // A row of the wide list: the icon, the page's name, and its count at the end.
                let wide = area.w > dock::CELL + 0.5;
                let current = snapshot.selected.is_some_and(|id| group.tabs.contains(&id));
                if wide && current {
                    draw::round(ctx, area, RADIUS, theme.pressed)?;
                } else if t > 0.0 {
                    draw::round(ctx, area, RADIUS, draw::mix(bar_theme.surface, bar_theme.hover, t))?;
                }
                let icon_x = if wide { area.x + 9.0 } else { area.x + (area.w - ICON) / 2.0 };
                let icon = Area::new(icon_x, area.y + (area.h - ICON) / 2.0, ICON, ICON);
                // An opaque plate under the icon, and the unblended theme's ink, so a letter or a
                // transparent favicon stays readable on a coloured bar.
                draw::round(ctx, icon, 4.0, theme.surface)?;
                match representative(group, snapshot) {
                    Some(index) => {
                        let tab = &snapshot.tabs[index];
                        view::site_icon(ctx, icon, tab, snapshot.profile, shell, theme)?;
                    }
                    None => icons::draw(ctx, icon, Icon::Globe, theme.dim)?,
                }
                if group.tabs.len() > 1 {
                    let badge = if wide {
                        Area::new(area.right() - 30.0, area.y + (area.h - 18.0) / 2.0, 20.0, 18.0)
                    } else {
                        Area::new(area.right() - 16.0, area.bottom() - 14.0, 16.0, 14.0)
                    };
                    draw::round(ctx, badge, 4.0, theme.field)?;
                    draw::centred(ctx, &group.tabs.len().to_string(), badge, &small, theme.dim)?;
                }
                if wide && let Some(index) = representative(group, snapshot) {
                    let end = if group.tabs.len() > 1 { 38.0 } else { 10.0 };
                    let x = icon.right() + 10.0;
                    let name = Area::new(x, area.y, (area.right() - end - x).max(0.0), area.h);
                    draw::label(ctx, snapshot.tabs[index].label(), name, ui, if current { theme.text } else { theme.dim })?;
                }
                if current {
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
