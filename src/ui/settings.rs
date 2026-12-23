//! The settings card: one box over the window with the settings that work, in the Lunia
//! shape: a title row, then groups (Layout, Bar, Look, Language) that scroll inside it.
//! Every change applies at once behind the card, and is saved by the registry.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Font, FontWeight};

use super::draw::{self, Area, FOCUS_RING, POPUP_RADIUS, RADIUS, Theme};
use super::icons::{self, Icon};
use super::lang::Text;
use super::Shell;
use crate::storage::settings::{BarStyle, Edge, LanguageChoice, Place, TabLayout, ThemeChoice};

const CARD_W: f32 = 600.0;
const CARD_MAX_H: f32 = 640.0;
const HEAD: f32 = 60.0;
const PAD: f32 = 16.0;
const CAPTION: f32 = 24.0;
const ROW: f32 = 62.0;
const GROUP_GAP: f32 = 18.0;
/// The first picture row: the four window pictures. The second: the two old modes.
const PICTURES: f32 = 132.0;
const PICTURES2: f32 = 112.0;
/// The preset pictures' row: its picture and caption, then a 12 px gap to the next row.
const PRESET_ROW: f32 = 104.0;
/// The Bar group's padding above and below its rows, as the Layout group has above.
const BAR_PAD: f32 = 8.0;
/// The window picture of a choice.
const THUMB_W: f32 = 112.0;
const THUMB_H: f32 = 68.0;
const LAYOUT_BOX: f32 = PRESET_ROW + PICTURES2 + 2.0 * ROW;
const BAR_BOX: f32 = 4.0 * ROW + 2.0 * BAR_PAD;
const LOOK_BOX: f32 = PICTURES + 3.0 * ROW;
const LANGUAGE_BOX: f32 = ROW;

/// The four edge layouts the Layout group offers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Preset {
    Bottom,
    Top,
    Left,
    Split,
}

impl Preset {
    const ALL: [Preset; 4] = [Preset::Bottom, Preset::Top, Preset::Left, Preset::Split];

    /// The sites edge and the bar edge of the preset.
    pub const fn edges(self) -> (Edge, Edge) {
        match self {
            Self::Bottom => (Edge::Bottom, Edge::Bottom),
            Self::Top => (Edge::Top, Edge::Top),
            Self::Left => (Edge::Left, Edge::Left),
            Self::Split => (Edge::Left, Edge::Bottom),
        }
    }

    /// The preset with these edges, if one has them.
    pub fn of(sites: Edge, bar: Edge) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.edges() == (sites, bar))
    }
}

/// What the card can change, and the control that changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Done,
    Preset(Preset),
    Mode(TabLayout),
    SitesEdge,
    BarEdge,
    Floating,
    Place(Place),
    HideScroll,
    PagePictures,
    Theme(ThemeChoice),
    Blend,
    Icons,
    DarkPages,
    Language,
}

/// The card's place, its scrollable body, and every control in it, all in window
/// coordinates for `scroll` pixels down the body.
pub struct Built {
    pub card: Area,
    pub body: Area,
    pub items: Vec<(Item, Area)>,
    pub captions: Vec<(Text, Area)>,
    pub boxes: Vec<Area>,
    /// The place row's area: its name and note sit on its left, its segments on its right.
    pub place_row: Area,
    pub content: f32,
}

/// The card's place in a window of `size`, centred.
pub fn card(size: (f32, f32)) -> Area {
    let w = CARD_W.min(size.0 - 2.0 * PAD).max(0.0);
    let h = CARD_MAX_H.min(size.1 - 2.0 * PAD).max(0.0);
    Area::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h)
}

fn body_of(c: Area) -> Area {
    Area::new(c.x, c.y + HEAD, c.w, (c.h - HEAD).max(0.0))
}

/// How far the body can scroll.
pub fn max_scroll(size: (f32, f32)) -> f32 {
    let body = body_of(card(size));
    (build(size, 0.0).content - body.h).max(0.0)
}

fn done_button(c: Area) -> Area {
    Area::new(c.right() - PAD - 84.0, c.y + 14.0, 84.0, 30.0)
}

/// A row's switch, dropdown and segmented control, at the row's right end.
fn switch(row: Area) -> Area {
    Area::new(row.right() - 16.0 - 40.0, row.y + (ROW - 22.0) / 2.0, 40.0, 22.0)
}

fn dropdown(row: Area) -> Area {
    Area::new(row.right() - 16.0 - 150.0, row.y + (ROW - 30.0) / 2.0, 150.0, 30.0)
}

const SEG_W: f32 = 56.0;

fn segment(row: Area, index: usize, count: usize) -> Area {
    let w = SEG_W * count as f32;
    Area::new(row.right() - 16.0 - w + index as f32 * SEG_W, row.y + (ROW - 28.0) / 2.0, SEG_W, 28.0)
}

/// The controls and captions of the card, scrolled by `scroll`.
pub fn build(size: (f32, f32), scroll: f32) -> Built {
    let c = card(size);
    let body = body_of(c);
    let x = c.x + PAD;
    let w = c.w - 2.0 * PAD;
    let mut y = body.y + PAD - scroll;
    let top = y;
    let mut items = Vec::new();
    let mut captions = Vec::new();
    let mut boxes = Vec::new();

    // Layout: the four window pictures, the two modes, then the two edge dropdowns.
    captions.push((Text::GroupLayout, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    let layout = Area::new(x, y, w, LAYOUT_BOX);
    boxes.push(layout);
    let slot = w / 4.0;
    for (i, preset) in Preset::ALL.into_iter().enumerate() {
        items.push((Item::Preset(preset), Area::new(x + i as f32 * slot, y + 8.0, slot, PRESET_ROW - 8.0)));
    }
    // The modes sit on the preset grid, starting at the left column.
    let modes_y = y + PRESET_ROW;
    for (i, mode) in [TabLayout::Sidebar, TabLayout::OneLine].into_iter().enumerate() {
        items.push((Item::Mode(mode), Area::new(x + i as f32 * slot, modes_y, slot, PICTURES2)));
    }
    let sites_row = Area::new(x, modes_y + PICTURES2, w, ROW);
    items.push((Item::SitesEdge, sites_row));
    items.push((Item::BarEdge, Area::new(x, sites_row.bottom(), w, ROW)));
    y += LAYOUT_BOX + GROUP_GAP;

    // Bar: floating, its place along the edge, hiding on scroll, page pictures.
    captions.push((Text::GroupBar, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    boxes.push(Area::new(x, y, w, BAR_BOX));
    let floating = Area::new(x, y + BAR_PAD, w, ROW);
    items.push((Item::Floating, floating));
    let place_row = Area::new(x, floating.bottom(), w, ROW);
    for (i, place) in [Place::Start, Place::Middle, Place::End].into_iter().enumerate() {
        items.push((Item::Place(place), segment(place_row, i, 3)));
    }
    items.push((Item::HideScroll, Area::new(x, place_row.bottom(), w, ROW)));
    items.push((Item::PagePictures, Area::new(x, place_row.bottom() + ROW, w, ROW)));
    y += BAR_BOX + GROUP_GAP;

    // Look: match the system, light, dark; then blend, site icons, dark pages.
    captions.push((Text::GroupLook, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    boxes.push(Area::new(x, y, w, LOOK_BOX));
    for (i, choice) in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark].into_iter().enumerate() {
        items.push((Item::Theme(choice), Area::new(x + i as f32 * w / 3.0, y, w / 3.0, PICTURES)));
    }
    let look_rows = y + PICTURES;
    items.push((Item::Blend, Area::new(x, look_rows, w, ROW)));
    items.push((Item::Icons, Area::new(x, look_rows + ROW, w, ROW)));
    items.push((Item::DarkPages, Area::new(x, look_rows + 2.0 * ROW, w, ROW)));
    y += LOOK_BOX + GROUP_GAP;

    // Language.
    captions.push((Text::GroupLanguage, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    boxes.push(Area::new(x, y, w, LANGUAGE_BOX));
    items.push((Item::Language, Area::new(x, y, w, ROW)));
    y += LANGUAGE_BOX;

    items.push((Item::Done, done_button(c)));
    let content = y - top + PAD;
    Built { card: c, body, items, captions, boxes, place_row, content }
}

/// The control under `point`, if any; the body's controls only inside the body.
pub fn item_at(size: (f32, f32), point: (f32, f32), scroll: f32) -> Option<Item> {
    let built = build(size, scroll);
    built
        .items
        .into_iter()
        .find(|(item, a)| a.contains(point) && (*item == Item::Done || built.body.contains(point)))
        .map(|(item, _)| item)
}

/// Whether `point` is on the card itself.
pub fn card_contains(size: (f32, f32), point: (f32, f32)) -> bool {
    card(size).contains(point)
}

/// Where a dropdown's menu opens: under the dropdown of `item`.
pub fn menu_at(size: (f32, f32), scroll: f32, item: Item) -> (f32, f32) {
    let built = build(size, scroll);
    let row = built.items.iter().find(|(i, _)| *i == item).map_or(Area::new(0.0, 0.0, 0.0, 0.0), |(_, a)| *a);
    let d = dropdown(row);
    (d.x, d.bottom() + 4.0)
}

/// The window picture of a preset: a page, the site dots and the address pill in their strips.
fn preset_picture(ctx: &mut dyn DrawingContext, a: Area, sites: Edge, bar: Edge, theme: &Theme) -> AureaResult<()> {
    draw::round(ctx, a, 6.0, theme.border)?;
    let inner = Area::new(a.x + 1.0, a.y + 1.0, a.w - 2.0, a.h - 2.0);
    draw::fill(ctx, inner, theme.page)?;
    // The strip on an edge, and the rest of the window beside it.
    let cut = |e: Edge, rest: Area| -> (Area, Area) {
        let (t_v, t_h) = (inner.w * 0.2, inner.h * 0.24);
        match e {
            Edge::Left => (Area::new(rest.x, rest.y, t_v, rest.h), Area::new(rest.x + t_v, rest.y, rest.w - t_v, rest.h)),
            Edge::Right => (Area::new(rest.right() - t_v, rest.y, t_v, rest.h), Area::new(rest.x, rest.y, rest.w - t_v, rest.h)),
            Edge::Top => (Area::new(rest.x, rest.y, rest.w, t_h), Area::new(rest.x, rest.y + t_h, rest.w, rest.h - t_h)),
            Edge::Bottom => (Area::new(rest.x, rest.bottom() - t_h, rest.w, t_h), Area::new(rest.x, rest.y, rest.w, rest.h - t_h)),
        }
    };
    if sites == bar {
        let (strip, _) = cut(sites, inner);
        draw::fill(ctx, strip, theme.surface)?;
        mini_dots(ctx, strip, matches!(sites, Edge::Left | Edge::Right), theme)?;
        mini_pill(ctx, strip, matches!(sites, Edge::Left | Edge::Right), theme)?;
    } else {
        // The vertical edge is cut first, as in the window.
        let (first, second) = if matches!(sites, Edge::Left | Edge::Right) { (sites, bar) } else { (bar, sites) };
        let (s1, rest) = cut(first, inner);
        let (s2, _) = cut(second, rest);
        for (strip, edge, is_sites) in [(s1, first, first == sites), (s2, second, second == sites)] {
            draw::fill(ctx, strip, theme.surface)?;
            let vertical = matches!(edge, Edge::Left | Edge::Right);
            if is_sites {
                mini_dots(ctx, strip, vertical, theme)?;
            } else {
                mini_pill(ctx, strip, vertical, theme)?;
            }
        }
    }
    Ok(())
}

/// Three small site squares along a strip: a column on a vertical one, a row otherwise.
fn mini_dots(ctx: &mut dyn DrawingContext, strip: Area, vertical: bool, theme: &Theme) -> AureaResult<()> {
    let colors = [theme.accent, theme.dim, theme.border];
    for (i, color) in colors.into_iter().enumerate() {
        let step = i as f32 * 7.0;
        let dot = if vertical {
            Area::new(strip.x + (strip.w - 4.0) / 2.0, strip.y + 4.0 + step, 4.0, 4.0)
        } else {
            Area::new(strip.x + 4.0 + step, strip.y + (strip.h - 4.0) / 2.0, 4.0, 4.0)
        };
        draw::round(ctx, dot, 1.0, color)?;
    }
    Ok(())
}

/// The address pill along a strip; on a vertical one, a small square for the search button.
fn mini_pill(ctx: &mut dyn DrawingContext, strip: Area, vertical: bool, theme: &Theme) -> AureaResult<()> {
    let pill = if vertical {
        Area::new(strip.x + (strip.w - 6.0) / 2.0, strip.y + strip.h - 14.0, 6.0, 6.0)
    } else {
        Area::new(strip.x + strip.w * 0.4, strip.y + (strip.h - 5.0) / 2.0, strip.w * 0.5, 5.0)
    };
    draw::round(ctx, pill, 2.5, theme.faint)
}

/// The settings card, over a dimmed window.
pub fn draw(
    ctx: &mut dyn DrawingContext,
    size: (f32, f32),
    shell: &Shell,
    hovered: Option<Item>,
    ui: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let scroll = shell.settings_scroll;
    let built = build(size, scroll);
    let bold = Font::new(shell.lang.font_family(), 15.0).weight(FontWeight::Bold);
    let caption = Font::new(shell.lang.font_family(), 11.0).weight(FontWeight::Bold);
    let small = Font::new(shell.lang.font_family(), 12.0);
    draw::fill(ctx, Area::new(0.0, 0.0, size.0, size.1), theme.dimming)?;
    let c = built.card;
    draw::shadow(ctx, c, POPUP_RADIUS, theme.shadow)?;
    draw::round(ctx, c, POPUP_RADIUS, theme.surface)?;
    draw::round_outline(ctx, c, POPUP_RADIUS, 1.0, theme.border)?;
    let title = Area::new(c.x + 24.0, c.y + 14.0, c.w - 150.0, 30.0);
    draw::label(ctx, shell.lang.text(Text::SettingsTitle), title, &bold, theme.text)?;
    let done = done_button(c);
    let hot = hovered == Some(Item::Done);
    draw::round(ctx, done, RADIUS, if hot { theme.hover } else { theme.field })?;
    draw::centred(ctx, shell.lang.text(Text::SettingsDone), done, &small, theme.text)?;

    // The body scrolls: its content is clipped to it.
    let body = built.body;
    ctx.save()?;
    draw::clip_round(ctx, body, 0.0)?;
    for (text, area) in &built.captions {
        draw::text(ctx, shell.lang.text(*text), area.x + 4.0, area.y + 4.0, &caption, theme.dim)?;
    }
    for area in &built.boxes {
        draw::round(ctx, *area, RADIUS, theme.raised)?;
        draw::round_outline(ctx, *area, RADIUS, 1.0, theme.border)?;
    }
    let registry = shell.registry.borrow();
    let settings = registry.settings();
    drop(registry);
    text_pair(ctx, built.place_row, shell.lang.text(Text::PlaceOnEdge), shell.lang.text(Text::PlaceOnEdgeNote), ui, &small, theme)?;
    for (item, area) in &built.items {
        let hot = hovered == Some(*item);
        draw_item(ctx, *item, *area, hot, &settings, shell, &small, theme)?;
    }
    ctx.restore()?;
    if built.content > body.h {
        let track = Area::new(c.right() - 8.0, body.y + 6.0, 4.0, body.h - 12.0);
        let thumb_h = (track.h * body.h / built.content).max(24.0);
        let max = built.content - body.h;
        let thumb_y = track.y + (track.h - thumb_h) * (scroll / max).clamp(0.0, 1.0);
        draw::round(ctx, Area::new(track.x, thumb_y, track.w, thumb_h), 2.0, theme.border)?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn draw_item(
    ctx: &mut dyn DrawingContext,
    item: Item,
    area: Area,
    hot: bool,
    settings: &crate::storage::settings::Settings,
    shell: &Shell,
    small: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let lang = &shell.lang;
    let floating = settings.bar_style == BarStyle::Floating;
    match item {
        Item::Done => Ok(()),
        Item::Preset(preset) => {
            let (sites, bar) = preset.edges();
            let picked = settings.tabs == TabLayout::Dock && Preset::of(settings.sites_edge, settings.bar_edge) == Some(preset);
            let name = match preset {
                Preset::Bottom => Text::LayoutBottom,
                Preset::Top => Text::LayoutTop,
                Preset::Left => Text::LayoutLeft,
                Preset::Split => Text::LayoutSplit,
            };
            let picture = Area::new(area.x + (area.w - THUMB_W) / 2.0, area.y + 8.0, THUMB_W, THUMB_H);
            preset_picture(ctx, picture, sites, bar, theme)?;
            if picked {
                draw::round_outline(ctx, Area::new(picture.x - 3.0, picture.y - 3.0, picture.w + 6.0, picture.h + 6.0), RADIUS, FOCUS_RING, theme.accent)?;
            } else if hot {
                draw::round_outline(ctx, picture, RADIUS, 1.0, theme.faint)?;
            }
            draw::centred(ctx, lang.text(name), Area::new(area.x, picture.bottom() + 6.0, area.w, 18.0), small, if picked { theme.text } else { theme.dim })
        }
        Item::Mode(mode) => {
            let selected = settings.tabs == mode;
            let text = if mode == TabLayout::Sidebar { Text::TabsSidebar } else { Text::TabsOneLine };
            // The same picture box as the layout pictures, so the rows match in size.
            let picture = Area::new(area.x + (area.w - THUMB_W) / 2.0, area.y + 8.0, THUMB_W, THUMB_H);
            thumb(ctx, picture, Kind::Tabs(mode), theme)?;
            if selected {
                draw::round_outline(ctx, Area::new(picture.x - 3.0, picture.y - 3.0, picture.w + 6.0, picture.h + 6.0), RADIUS, FOCUS_RING, theme.accent)?;
            } else if hot {
                draw::round_outline(ctx, picture, RADIUS, 1.0, theme.faint)?;
            }
            draw::centred(ctx, lang.text(text), Area::new(area.x, picture.bottom() + 6.0, area.w, 18.0), small, if selected { theme.text } else { theme.dim })
        }
        Item::Theme(choice) => {
            let text = match choice {
                ThemeChoice::System => Text::ThemeSystem,
                ThemeChoice::Light => Text::ThemeLight,
                ThemeChoice::Dark => Text::ThemeDark,
            };
            tile(ctx, area, hot, settings.theme == choice, Kind::Theme(choice), lang.text(text), small, theme)
        }
        Item::SitesEdge | Item::BarEdge => {
            if hot {
                draw::round(ctx, area, RADIUS, theme.hover)?;
            }
            let (name, note, edge) = if item == Item::SitesEdge {
                (Text::LayoutSites, Text::LayoutSitesNote, settings.sites_edge)
            } else {
                (Text::LayoutBar, Text::LayoutBarNote, settings.bar_edge)
            };
            text_pair(ctx, area, lang.text(name), lang.text(note), &ui_font(lang), small, theme)?;
            let d = dropdown(area);
            draw::round(ctx, d, 7.0, theme.field)?;
            draw::round_outline(ctx, d, 7.0, 1.0, theme.border)?;
            let edge_text = match edge {
                Edge::Left => Text::EdgeLeft,
                Edge::Top => Text::EdgeTop,
                Edge::Right => Text::EdgeRight,
                Edge::Bottom => Text::EdgeBottom,
            };
            draw::label(ctx, lang.text(edge_text), Area::new(d.x + 12.0, d.y, d.w - 40.0, d.h), &ui_font(lang), theme.text)?;
            icons::draw(ctx, Area::new(d.right() - 24.0, d.y + (d.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE), Icon::ChevronDown, theme.dim)
        }
        Item::Floating => {
            if hot {
                draw::round(ctx, area, RADIUS, theme.hover)?;
            }
            text_pair(ctx, area, lang.text(Text::Floating), lang.text(Text::FloatingNote), &ui_font(lang), small, theme)?;
            toggle(ctx, switch(area), floating, theme)
        }
        Item::Place(place) => {
            // Drawn once, for the row's three segments; dim when the bar is not floating.
            let segs = [(Place::Start, Text::PlaceStart), (Place::Middle, Text::PlaceMiddle), (Place::End, Text::PlaceEnd)];
            let index = segs.iter().position(|(p, _)| *p == place).unwrap_or(0);
            let on = settings.bar_place == place;
            // The three segments read as one control: one track outline, the chosen part raised.
            // Off unless the bar floats: the row is dimmed and its clicks are ignored.
            let seg0 = Area::new(area.x - index as f32 * SEG_W, area.y, SEG_W * 3.0, area.h);
            if index == 0 {
                draw::round(ctx, seg0, 7.0, if floating { theme.field } else { theme.hover })?;
                draw::round_outline(ctx, seg0, 7.0, 1.0, theme.border)?;
            }
            if on && floating {
                draw::round(ctx, area, 7.0, theme.raised)?;
                draw::round_outline(ctx, area, 7.0, 1.0, theme.accent)?;
            }
            let color = match (floating, on) {
                (false, _) => theme.faint,
                (true, true) => theme.text,
                (true, false) => theme.dim,
            };
            draw::centred(ctx, lang.text(segs[index].1), area, small, color)
        }
        Item::HideScroll | Item::PagePictures | Item::Blend | Item::Icons | Item::DarkPages => {
            if hot {
                draw::round(ctx, area, RADIUS, theme.hover)?;
            }
            let (name, note, on) = match item {
                Item::HideScroll => (Text::HideOnScroll, Text::HideOnScrollNote, settings.hide_on_scroll),
                Item::PagePictures => (Text::PagePictures, Text::PagePicturesNote, settings.page_pictures),
                Item::Blend => (Text::BlendWithPage, Text::BlendWithPageNote, settings.blend),
                Item::Icons => (Text::ShowIcons, Text::ShowIconsNote, settings.show_icons),
                _ => (Text::DarkPages, Text::DarkPagesNote, settings.dark_pages),
            };
            text_pair(ctx, area, lang.text(name), lang.text(note), &ui_font(lang), small, theme)?;
            toggle(ctx, switch(area), on, theme)
        }
        Item::Language => {
            if hot {
                draw::round(ctx, area, RADIUS, theme.hover)?;
            }
            text_pair(ctx, area, lang.text(Text::LanguageName), lang.text(Text::LanguageNote), &ui_font(lang), small, theme)?;
            let d = dropdown(area);
            draw::round(ctx, d, 7.0, theme.field)?;
            draw::round_outline(ctx, d, 7.0, 1.0, theme.border)?;
            let name = match settings.language {
                LanguageChoice::System => Text::LangSystem,
                LanguageChoice::English => Text::LangEnglish,
                LanguageChoice::Korean => Text::LangKorean,
            };
            draw::label(ctx, lang.text(name), Area::new(d.x + 12.0, d.y, d.w - 40.0, d.h), &ui_font(lang), theme.text)?;
            icons::draw(ctx, Area::new(d.right() - 24.0, d.y + (d.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE), Icon::ChevronDown, theme.dim)
        }
    }
}

/// The font of a row's name.
fn ui_font(lang: &super::lang::Lang) -> Font {
    Font::new(lang.font_family(), 13.0)
}

/// The name and the note of a row, on its left.
fn text_pair(
    ctx: &mut dyn DrawingContext,
    row: Area,
    name: &str,
    note: &str,
    ui: &Font,
    small: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    // The name and its note are centred on the row, as its controls are.
    const NAME: f32 = 18.0;
    const NOTE: f32 = 16.0;
    let top = row.y + (row.h - (NAME + NOTE)) / 2.0;
    draw::text(ctx, name, row.x + 16.0, top, ui, theme.text)?;
    draw::text(ctx, note, row.x + 16.0, top + NAME, small, theme.dim)
}

/// A switch: an accent track when on, a knob on the right.
fn toggle(ctx: &mut dyn DrawingContext, track: Area, on: bool, theme: &Theme) -> AureaResult<()> {
    let color = if on { theme.accent } else { theme.pressed };
    draw::round(ctx, track, track.h / 2.0, color)?;
    let knob = track.h - 4.0;
    let x = if on { track.right() - knob - 2.0 } else { track.x + 2.0 };
    draw::round(ctx, Area::new(x, track.y + 2.0, knob, knob), knob / 2.0, theme.raised)
}

/// What a tile's picture shows.
#[derive(Clone, Copy)]
enum Kind {
    Theme(ThemeChoice),
    Tabs(TabLayout),
}

/// A choice: its picture, its name, and a ring when it is the current one.
#[allow(clippy::too_many_arguments)]
fn tile(
    ctx: &mut dyn DrawingContext,
    area: Area,
    hot: bool,
    selected: bool,
    kind: Kind,
    name: &str,
    small: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let picture = Area::new(area.x + (area.w - 96.0) / 2.0, area.y + 8.0, 96.0, 56.0);
    thumb(ctx, picture, kind, theme)?;
    draw::centred(ctx, name, Area::new(area.x, picture.bottom() + 6.0, area.w, 18.0), small, if selected { theme.text } else { theme.dim })?;
    if selected {
        let ring = Area::new(picture.x - 3.0, picture.y - 3.0, picture.w + 6.0, picture.h + 6.0);
        draw::round_outline(ctx, ring, RADIUS, FOCUS_RING, theme.accent)?;
    } else if hot {
        draw::round_outline(ctx, picture, RADIUS, 1.0, theme.faint)?;
    }
    Ok(())
}

/// A small window drawn for a choice: light, dark, or split for the system;
/// a sidebar or a single line of tabs.
fn thumb(ctx: &mut dyn DrawingContext, a: Area, kind: Kind, theme: &Theme) -> AureaResult<()> {
    let light = Theme::LIGHT;
    let dark = Theme::DARK;
    draw::round(ctx, a, 6.0, theme.border)?;
    let inner = Area::new(a.x + 1.0, a.y + 1.0, a.w - 2.0, a.h - 2.0);
    match kind {
        Kind::Theme(ThemeChoice::Light) => fill_window(ctx, inner, &light, false)?,
        Kind::Theme(ThemeChoice::Dark) => fill_window(ctx, inner, &dark, false)?,
        Kind::Theme(ThemeChoice::System) => {
            let half = inner.w / 2.0;
            fill_window(ctx, Area::new(inner.x, inner.y, half, inner.h), &light, false)?;
            fill_window(ctx, Area::new(inner.x + half, inner.y, inner.w - half, inner.h), &dark, false)?;
        }
        // The layout pictures follow the app's theme, so they are dark in dark mode.
        Kind::Tabs(TabLayout::Sidebar) => {
            fill_window(ctx, inner, theme, true)?;
        }
        Kind::Tabs(TabLayout::OneLine) | Kind::Tabs(TabLayout::Dock) => {
            draw::fill(ctx, inner, theme.page)?;
            draw::fill(ctx, Area::new(inner.x, inner.y, inner.w, 12.0), theme.surface)?;
            for i in 0..3 {
                let x = inner.x + 6.0 + i as f32 * 22.0;
                let color = if i == 0 { theme.accent } else { theme.border };
                draw::round(ctx, Area::new(x, inner.y + 4.0, 16.0, 4.0), 2.0, color)?;
            }
        }
    }
    Ok(())
}

/// A window's surface: a page, and optionally a sidebar strip with its rows.
fn fill_window(ctx: &mut dyn DrawingContext, a: Area, t: &Theme, sidebar: bool) -> AureaResult<()> {
    draw::fill(ctx, a, t.page)?;
    if sidebar {
        let strip = Area::new(a.x, a.y, a.w * 0.36, a.h);
        draw::fill(ctx, strip, t.surface)?;
        for i in 0..3 {
            let y = a.y + 8.0 + i as f32 * 9.0;
            let color: Color = if i == 0 { t.accent } else { t.border };
            draw::round(ctx, Area::new(a.x + 5.0, y, strip.w - 10.0, 4.0), 2.0, color)?;
        }
    }
    Ok(())
}
