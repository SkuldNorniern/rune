//! The settings card: one box over the window with the settings that work, in the Lunia
//! shape: a title row, then groups (Sites, Address bar, Look, Language) that scroll inside it.
//! Every change applies at once behind the card, and is saved by the registry.

use aurea::AureaResult;
use aurea::render::{DrawingContext, Font, FontWeight};

use super::dock;
use super::draw::{self, Area, FOCUS_RING, POPUP_RADIUS, RADIUS, Theme};
use super::icons::{self, Icon};
use super::lang::Text;
use super::Shell;
use crate::storage::settings::{BarStyle, Edge, LanguageChoice, Place, Settings, TabLayout, ThemeChoice};

const CARD_W: f32 = 600.0;
const CARD_MAX_H: f32 = 640.0;
const HEAD: f32 = 60.0;
const PAD: f32 = 16.0;
const CAPTION: f32 = 24.0;
const ROW: f32 = 54.0;
const GROUP_GAP: f32 = 18.0;
/// The row of theme pictures, and the row of window pictures of a dock part.
const PICTURES: f32 = 112.0;
const PART_PICTURES: f32 = 118.0;
/// The largest window picture; it shrinks to its slot.
const THUMB: (f32, f32) = (104.0, 66.0);
/// Rows under the pictures: the sites', and the bar's.
const SITES_ROWS: f32 = 5.0;
const BAR_ROWS: f32 = 3.0;
const LOOK_BOX: f32 = PICTURES + 3.0 * ROW;
const LANGUAGE_BOX: f32 = ROW;

/// The settings the layout groups show. The old sidebar layout reads as a wide list on the
/// left with the bar on top, which is what a change to it starts from.
fn shown(settings: &Settings) -> Settings {
    let mut s = *settings;
    if s.tabs == TabLayout::Sidebar {
        s.sites_edge = Edge::Left;
        s.sites_names = true;
        s.sites_style = BarStyle::Fixed;
        s.bar_edge = Edge::Top;
        s.bar_style = BarStyle::Fixed;
    }
    s
}

/// Whether a control has something to change now; the others are dim and ignore clicks.
fn enabled(item: Item, s: &Settings) -> bool {
    let in_tab = s.tabs == TabLayout::OneLine;
    match item {
        Item::SitesNames => !in_tab && dock::is_vertical(s.sites_edge),
        Item::SitesFloat | Item::SitesHide | Item::Float | Item::Hide => !in_tab,
        Item::SitesPlace(_) => !in_tab && s.sites_style == BarStyle::Floating,
        Item::Place(_) => !in_tab && s.bar_style == BarStyle::Floating,
        _ => true,
    }
}

/// Applies a click on a layout control. Returns false for a control that is none.
pub fn apply(item: Item, settings: &mut Settings) -> bool {
    let mut s = shown(settings);
    if !enabled(item, &s) {
        return true;
    }
    let shared = dock::shares_strip(&s);
    let flip = |style: BarStyle| if style == BarStyle::Floating { BarStyle::Fixed } else { BarStyle::Floating };
    match item {
        Item::SitesAt(edge) => s.sites_edge = edge,
        Item::BarAt(edge) => s.bar_edge = edge,
        Item::InTab => {
            settings.tabs = TabLayout::OneLine;
            return true;
        }
        Item::SitesNames => s.sites_names = !s.sites_names,
        Item::SitesFloat => s.sites_style = flip(s.sites_style),
        Item::Float => s.bar_style = flip(s.bar_style),
        // A shared strip has one place and hides as one.
        Item::SitesPlace(place) if shared => s.bar_place = place,
        Item::SitesPlace(place) => s.sites_place = place,
        Item::Place(place) => s.bar_place = place,
        Item::SitesHide if shared => s.hide_on_scroll = !s.hide_on_scroll,
        Item::SitesHide => s.sites_hide = !s.sites_hide,
        Item::Hide => s.hide_on_scroll = !s.hide_on_scroll,
        _ => return false,
    }
    s.tabs = TabLayout::Dock;
    *settings = s;
    true
}

/// What the card can change, and the control that changes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Done,
    /// Puts the sites on an edge.
    SitesAt(Edge),
    /// Shows the sites as a wide list with names.
    SitesNames,
    SitesFloat,
    SitesPlace(Place),
    SitesHide,
    /// Puts the address bar on an edge.
    BarAt(Edge),
    /// Puts the address in the selected tab, all in one line.
    InTab,
    Float,
    Place(Place),
    Hide,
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
    /// The place rows of the sites and the bar: name and note on the left, segments on the right.
    pub place_rows: [Area; 2],
    /// The hairlines between the rows of a box.
    pub lines: Vec<Area>,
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

    let mut lines = Vec::new();
    let mut rows = |x: f32, y: f32, n: f32| {
        for i in 0..n as usize {
            lines.push(Area::new(x + 1.0, y + i as f32 * ROW, w - 2.0, 1.0));
        }
    };

    // Sites: the four edges, then their own options.
    captions.push((Text::GroupSites, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    boxes.push(Area::new(x, y, w, PART_PICTURES + SITES_ROWS * ROW));
    let edges = [Edge::Left, Edge::Right, Edge::Top, Edge::Bottom];
    let inner = w - 16.0;
    for (i, edge) in edges.into_iter().enumerate() {
        items.push((Item::SitesAt(edge), Area::new(x + 8.0 + i as f32 * inner / 4.0, y, inner / 4.0, PART_PICTURES)));
    }
    y += PART_PICTURES;
    rows(x, y, SITES_ROWS);
    let row = |i: f32| Area::new(x, y + i * ROW, w, ROW);
    items.push((Item::SitesNames, row(0.0)));
    items.push((Item::SitesFloat, row(1.0)));
    let sites_place = row(2.0);
    items.push((Item::SitesHide, row(3.0)));
    items.push((Item::PagePictures, row(4.0)));
    y += SITES_ROWS * ROW + GROUP_GAP;

    // Address bar: the four edges and the tab, then its own options.
    captions.push((Text::GroupBar, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    boxes.push(Area::new(x, y, w, PART_PICTURES + BAR_ROWS * ROW));
    let slot = |i: usize| Area::new(x + 8.0 + i as f32 * inner / 5.0, y, inner / 5.0, PART_PICTURES);
    for (i, edge) in [Edge::Top, Edge::Bottom, Edge::Left, Edge::Right].into_iter().enumerate() {
        items.push((Item::BarAt(edge), slot(i)));
    }
    items.push((Item::InTab, slot(4)));
    y += PART_PICTURES;
    rows(x, y, BAR_ROWS);
    let row = |i: f32| Area::new(x, y + i * ROW, w, ROW);
    items.push((Item::Float, row(0.0)));
    let bar_place = row(1.0);
    items.push((Item::Hide, row(2.0)));
    y += BAR_ROWS * ROW + GROUP_GAP;
    for (i, place) in [Place::Start, Place::Middle, Place::End].into_iter().enumerate() {
        items.push((Item::SitesPlace(place), segment(sites_place, i, 3)));
        items.push((Item::Place(place), segment(bar_place, i, 3)));
    }

    // Look: match the system, light, dark; then blend, site icons, dark pages.
    captions.push((Text::GroupLook, Area::new(x, y, w, CAPTION)));
    y += CAPTION;
    boxes.push(Area::new(x, y, w, LOOK_BOX));
    for (i, choice) in [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark].into_iter().enumerate() {
        items.push((Item::Theme(choice), Area::new(x + i as f32 * w / 3.0, y, w / 3.0, PICTURES)));
    }
    let look_rows = y + PICTURES;
    rows(x, look_rows, 3.0);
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
    Built { card: c, body, items, captions, boxes, place_rows: [sites_place, bar_place], lines, content }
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

/// A small window with the dock as `s` has it. The part the picture is for is lit: the sites'
/// squares or the address pill.
fn part_picture(ctx: &mut dyn DrawingContext, a: Area, s: &Settings, for_sites: bool, theme: &Theme) -> AureaResult<()> {
    draw::round(ctx, a, 6.0, theme.border)?;
    let window = Area::new(a.x + 1.0, a.y + 1.0, a.w - 2.0, a.h - 2.0);
    draw::round(ctx, window, 5.0, theme.page)?;
    let shared = dock::shares_strip(s);
    let mut parts = Vec::new();
    if !shared {
        parts.push((true, s.sites_edge, s.sites_style == BarStyle::Floating, s.sites_place));
    }
    parts.push((false, s.bar_edge, s.bar_style == BarStyle::Floating, s.bar_place));
    // The same order as in the window: fixed strips first, columns before rows.
    parts.sort_by_key(|p| (p.2, !dock::is_vertical(p.1)));
    let mut rest = window;
    for (is_sites, edge, floating, place) in parts {
        let vertical = dock::is_vertical(edge);
        let names = is_sites && dock::wide(s);
        let thick = if names { window.w * 0.3 } else if vertical { 12.0 } else { 11.0 };
        let strip = match edge {
            Edge::Left => Area::new(rest.x, rest.y, thick, rest.h),
            Edge::Right => Area::new(rest.right() - thick, rest.y, thick, rest.h),
            Edge::Top => Area::new(rest.x, rest.y, rest.w, thick),
            Edge::Bottom => Area::new(rest.x, rest.bottom() - thick, rest.w, thick),
        };
        let gap = if floating { 3.0 } else { 0.0 };
        match edge {
            Edge::Left => (rest.x, rest.w) = (rest.x + thick + gap, rest.w - thick - gap),
            Edge::Right => rest.w -= thick + gap,
            Edge::Top => (rest.y, rest.h) = (rest.y + thick + gap, rest.h - thick - gap),
            Edge::Bottom => rest.h -= thick + gap,
        }
        let strip = if floating {
            // An island: off the edge, as long as its part, at its place.
            let (dx, dy) = match edge {
                Edge::Left => (gap, 0.0),
                Edge::Right => (-gap, 0.0),
                Edge::Top => (0.0, gap),
                Edge::Bottom => (0.0, -gap),
            };
            let share = if is_sites { 0.55 } else { 0.72 };
            let at = |start: f32, len: f32| {
                let room = len - 2.0 * gap;
                let l = room * share;
                let off = match place {
                    Place::Start => 0.0,
                    Place::Middle => (room - l) / 2.0,
                    Place::End => room - l,
                };
                (start + gap + off, l)
            };
            let island = if vertical {
                let (y, h) = at(strip.y, strip.h);
                Area::new(strip.x + dx, y, strip.w, h)
            } else {
                let (x, w) = at(strip.x, strip.w);
                Area::new(x, strip.y + dy, w, strip.h)
            };
            draw::round(ctx, island, 3.0, theme.pressed)?;
            island
        } else {
            ctx.save()?;
            draw::clip_round(ctx, window, 5.0)?;
            draw::fill(ctx, strip, theme.pressed)?;
            ctx.restore()?;
            strip
        };
        let lit = |on: bool, i: usize| match (on, i) {
            (true, 0) => theme.accent,
            (true, _) => theme.dim,
            (false, _) => theme.faint,
        };
        if is_sites || shared {
            for i in 0..3 {
                let step = i as f32 * if names { 7.0 } else { 6.5 };
                let dot = if names {
                    Area::new(strip.x + 4.0, strip.y + 5.0 + step, strip.w - 8.0, 3.5)
                } else if vertical {
                    Area::new(strip.x + (strip.w - 4.0) / 2.0, strip.y + 5.0 + step, 4.0, 4.0)
                } else {
                    Area::new(strip.x + 5.0 + step, strip.y + (strip.h - 4.0) / 2.0, 4.0, 4.0)
                };
                draw::round(ctx, dot, 1.5, lit(for_sites, i))?;
            }
        }
        if !is_sites {
            let pill = if vertical {
                Area::new(strip.x + (strip.w - 5.0) / 2.0, strip.bottom() - 10.0, 5.0, 5.0)
            } else if shared {
                Area::new(strip.x + 28.0, strip.y + (strip.h - 4.0) / 2.0, (strip.w - 34.0).max(4.0), 4.0)
            } else {
                Area::new(strip.x + strip.w * 0.2, strip.y + (strip.h - 4.0) / 2.0, strip.w * 0.6, 4.0)
            };
            draw::round(ctx, pill, 2.0, lit(!for_sites, 0))?;
        }
    }
    Ok(())
}

/// The picture of the one line: the address is in the selected tab.
fn line_picture(ctx: &mut dyn DrawingContext, a: Area, theme: &Theme) -> AureaResult<()> {
    draw::round(ctx, a, 6.0, theme.border)?;
    let window = Area::new(a.x + 1.0, a.y + 1.0, a.w - 2.0, a.h - 2.0);
    draw::round(ctx, window, 5.0, theme.page)?;
    draw::round(ctx, Area::new(window.x, window.y, window.w, 11.0), 3.0, theme.hover)?;
    let unit = (window.w - 16.0) / 4.0;
    for (at, len, color) in [(0.0, 2.0, theme.accent), (2.0, 1.0, theme.faint), (3.0, 1.0, theme.faint)] {
        draw::round(ctx, Area::new(window.x + 5.0 + at * (unit + 1.5), window.y + 3.5, len * unit, 4.0), 2.0, color)?;
    }
    Ok(())
}

/// A window picture's slot: the picture, its name under it, and a ring when it is the one in use.
fn pick(ctx: &mut dyn DrawingContext, slot: Area, hot: bool, picked: bool, name: &str, small: &Font, theme: &Theme, paint: impl FnOnce(&mut dyn DrawingContext, Area) -> AureaResult<()>) -> AureaResult<()> {
    let w = THUMB.0.min(slot.w - 14.0).max(0.0);
    let h = (w * THUMB.1 / THUMB.0).round();
    let picture = Area::new((slot.x + (slot.w - w) / 2.0).round(), (slot.y + 14.0 + (THUMB.1 - h) / 2.0).round(), w.round(), h);
    paint(ctx, picture)?;
    if picked {
        draw::round_outline(ctx, Area::new(picture.x - 3.0, picture.y - 3.0, picture.w + 6.0, picture.h + 6.0), RADIUS, FOCUS_RING, theme.accent)?;
    } else if hot {
        draw::round_outline(ctx, Area::new(picture.x - 1.0, picture.y - 1.0, picture.w + 2.0, picture.h + 2.0), RADIUS, 1.0, theme.dim)?;
    }
    draw::centred(ctx, name, Area::new(slot.x, slot.y + 14.0 + THUMB.1 + 9.0, slot.w, 18.0), small, if picked { theme.text } else { theme.dim })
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
    let settings = shown(&shell.registry.borrow().settings());
    for line in &built.lines {
        draw::fill(ctx, *line, theme.border)?;
    }
    let quiet = Theme { text: theme.faint, dim: theme.faint, ..*theme };
    for (row, note, item) in [
        (built.place_rows[0], Text::PlaceOnEdgeSites, Item::SitesPlace(Place::Start)),
        (built.place_rows[1], Text::PlaceOnEdgeNote, Item::Place(Place::Start)),
    ] {
        let ink = if enabled(item, &settings) { theme } else { &quiet };
        text_pair(ctx, row, shell.lang.text(Text::PlaceOnEdge), shell.lang.text(note), ui, &small, ink)?;
    }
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
    settings: &Settings,
    shell: &Shell,
    small: &Font,
    theme: &Theme,
) -> AureaResult<()> {
    let lang = &shell.lang;
    let one_line = settings.tabs == TabLayout::OneLine;
    let shared = dock::shares_strip(settings);
    match item {
        Item::Done => Ok(()),
        Item::SitesAt(edge) => {
            let picture = Settings { sites_edge: edge, ..*settings };
            pick(ctx, area, hot, !one_line && settings.sites_edge == edge, lang.text(edge_text(edge)), small, theme, |ctx, a| part_picture(ctx, a, &picture, true, theme))
        }
        Item::BarAt(edge) => {
            let picture = Settings { bar_edge: edge, ..*settings };
            pick(ctx, area, hot, !one_line && settings.bar_edge == edge, lang.text(edge_text(edge)), small, theme, |ctx, a| part_picture(ctx, a, &picture, false, theme))
        }
        Item::InTab => pick(ctx, area, hot, one_line, lang.text(Text::InTheTab), small, theme, |ctx, a| line_picture(ctx, a, theme)),
        Item::Theme(choice) => {
            let text = match choice {
                ThemeChoice::System => Text::ThemeSystem,
                ThemeChoice::Light => Text::ThemeLight,
                ThemeChoice::Dark => Text::ThemeDark,
            };
            pick(ctx, area, hot, settings.theme == choice, lang.text(text), small, theme, |ctx, a| theme_picture(ctx, a, choice, theme))
        }
        Item::SitesPlace(place) | Item::Place(place) => {
            // The three segments read as one control: one track, the chosen part raised. Off
            // unless the part floats.
            let segs = [(Place::Start, Text::PlaceStart), (Place::Middle, Text::PlaceMiddle), (Place::End, Text::PlaceEnd)];
            let index = segs.iter().position(|(p, _)| *p == place).unwrap_or(0);
            let now = if matches!(item, Item::Place(_)) || shared { settings.bar_place } else { settings.sites_place };
            let on = enabled(item, settings);
            if index == 0 {
                let track = Area::new(area.x, area.y, SEG_W * 3.0, area.h);
                draw::round(ctx, track, 7.0, if on { theme.field } else { theme.raised })?;
                draw::round_outline(ctx, track, 7.0, 1.0, theme.border)?;
            }
            if on && now == place {
                let chosen = Area::new(area.x + 2.0, area.y + 2.0, area.w - 4.0, area.h - 4.0);
                draw::round(ctx, chosen, 5.0, theme.pressed)?;
            }
            let color = match (on, now == place) {
                (false, _) => theme.faint,
                (true, true) => theme.text,
                (true, false) if hot => theme.text,
                (true, false) => theme.dim,
            };
            draw::centred(ctx, lang.text(segs[index].1), area, small, color)
        }
        Item::SitesNames | Item::SitesFloat | Item::SitesHide | Item::Float | Item::Hide | Item::PagePictures | Item::Blend | Item::Icons | Item::DarkPages => {
            let live = enabled(item, settings);
            if hot && live {
                draw::round(ctx, area.inset(1.0), RADIUS, theme.hover)?;
            }
            let (name, note, on) = match item {
                Item::SitesNames => (Text::SitesNames, Text::SitesNamesNote, settings.sites_names),
                Item::SitesFloat => (Text::Floating, Text::FloatingNote, settings.sites_style == BarStyle::Floating),
                Item::Float => (Text::Floating, Text::FloatingNote, settings.bar_style == BarStyle::Floating),
                Item::SitesHide => (Text::HideOnScroll, Text::HideOnScrollNote, if shared { settings.hide_on_scroll } else { settings.sites_hide }),
                Item::Hide => (Text::HideOnScroll, Text::HideOnScrollNote, settings.hide_on_scroll),
                Item::PagePictures => (Text::PagePictures, Text::PagePicturesNote, settings.page_pictures),
                Item::Blend => (Text::BlendWithPage, Text::BlendWithPageNote, settings.blend),
                Item::Icons => (Text::ShowIcons, Text::ShowIconsNote, settings.show_icons),
                _ => (Text::DarkPages, Text::DarkPagesNote, settings.dark_pages),
            };
            let quiet = Theme { text: theme.faint, dim: theme.faint, ..*theme };
            text_pair(ctx, area, lang.text(name), lang.text(note), &ui_font(lang), small, if live { theme } else { &quiet })?;
            toggle(ctx, switch(area), on && live, theme)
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

/// The name of an edge.
fn edge_text(edge: Edge) -> Text {
    match edge {
        Edge::Left => Text::EdgeLeft,
        Edge::Top => Text::EdgeTop,
        Edge::Right => Text::EdgeRight,
        Edge::Bottom => Text::EdgeBottom,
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
    let color = if on { theme.accent } else { draw::mix(theme.pressed, theme.faint, 0.45) };
    draw::round(ctx, track, track.h / 2.0, color)?;
    let knob = track.h - 4.0;
    let x = if on { track.right() - knob - 2.0 } else { track.x + 2.0 };
    draw::round(ctx, Area::new(x, track.y + 2.0, knob, knob), knob / 2.0, theme.raised)
}

/// A small window in a choice of colours: light, dark, or half of each for the system's.
fn theme_picture(ctx: &mut dyn DrawingContext, a: Area, choice: ThemeChoice, theme: &Theme) -> AureaResult<()> {
    draw::round(ctx, a, 6.0, theme.border)?;
    let inner = Area::new(a.x + 1.0, a.y + 1.0, a.w - 2.0, a.h - 2.0);
    let window = |ctx: &mut dyn DrawingContext, a: Area, t: &Theme| -> AureaResult<()> {
        draw::fill(ctx, a, t.page)?;
        draw::fill(ctx, Area::new(a.x, a.y, a.w, 11.0), t.surface)?;
        draw::round(ctx, Area::new(a.x + 5.0, a.y + 3.5, a.w * 0.3, 4.0), 2.0, t.accent)?;
        for (i, share) in [0.7, 0.55, 0.62].into_iter().enumerate() {
            draw::round(ctx, Area::new(a.x + 6.0, a.y + 20.0 + i as f32 * 10.0, (a.w - 12.0) * share, 4.0), 2.0, t.border)?;
        }
        Ok(())
    };
    ctx.save()?;
    draw::clip_round(ctx, inner, 5.0)?;
    match choice {
        ThemeChoice::Light => window(ctx, inner, &Theme::LIGHT)?,
        ThemeChoice::Dark => window(ctx, inner, &Theme::DARK)?,
        ThemeChoice::System => {
            let half = inner.w / 2.0;
            window(ctx, Area::new(inner.x, inner.y, half, inner.h), &Theme::LIGHT)?;
            window(ctx, Area::new(inner.x + half, inner.y, inner.w - half, inner.h), &Theme::DARK)?;
        }
    }
    ctx.restore()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_part_changes_alone() {
        let mut s = Settings { sites_edge: Edge::Left, bar_edge: Edge::Bottom, ..Settings::default() };
        assert!(apply(Item::SitesFloat, &mut s) && apply(Item::SitesNames, &mut s) && apply(Item::SitesPlace(Place::End), &mut s));
        assert_eq!((s.sites_style, s.bar_style, s.sites_place, s.bar_place), (BarStyle::Floating, BarStyle::Fixed, Place::End, Place::Middle));
        assert!(dock::wide(&s));
        // The bar does not float, so its place stays.
        apply(Item::Place(Place::Start), &mut s);
        assert_eq!(s.bar_place, Place::Middle);
        apply(Item::Hide, &mut s);
        assert!(s.hide_on_scroll && !s.sites_hide);
    }

    #[test]
    fn a_shared_strip_is_one_and_splits_when_one_part_floats() {
        let mut s = Settings { sites_edge: Edge::Bottom, bar_edge: Edge::Bottom, ..Settings::default() };
        apply(Item::SitesHide, &mut s);
        assert!(s.hide_on_scroll);
        assert!(dock::shares_strip(&s));
        apply(Item::Float, &mut s);
        assert!(!dock::shares_strip(&s));
    }

    #[test]
    fn the_old_layouts_lead_into_the_parts() {
        let mut s = Settings { tabs: TabLayout::Sidebar, ..Settings::default() };
        apply(Item::BarAt(Edge::Bottom), &mut s);
        assert_eq!((s.tabs, s.sites_edge, s.bar_edge, s.sites_names), (TabLayout::Dock, Edge::Left, Edge::Bottom, true));
        apply(Item::InTab, &mut s);
        assert_eq!(s.tabs, TabLayout::OneLine);
        // Sites options wait for a dock.
        apply(Item::SitesFloat, &mut s);
        assert_eq!((s.tabs, s.sites_style), (TabLayout::OneLine, BarStyle::Fixed));
        apply(Item::SitesAt(Edge::Right), &mut s);
        assert_eq!((s.tabs, s.sites_edge), (TabLayout::Dock, Edge::Right));
    }
}
