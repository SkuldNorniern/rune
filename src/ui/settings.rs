//! The settings card: one box over the window with the settings that work.
//! Every change applies at once and is saved by the registry.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Font, FontWeight};

use super::draw::{self, Area, FOCUS_RING, POPUP_RADIUS, RADIUS, Theme};
use super::icons::{self, Icon};
use super::lang::Text;
use super::Shell;
use crate::storage::settings::{LanguageChoice, TabLayout, ThemeChoice};

pub const CARD_W: f32 = 600.0;
const CARD_H: f32 = 546.0;
const HEADER: f32 = 56.0;
const PAD: f32 = 16.0;
/// A row of a group: name and note on the left, a control on the right.
const ROW: f32 = 56.0;
/// The tile row at the top of a group.
const TILES: f32 = 100.0;
const TILE_H: f32 = 88.0;
const TILE_GAP: f32 = 8.0;
const THUMB_W: f32 = 96.0;
const THUMB_H: f32 = 56.0;

/// What the card can change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Theme(ThemeChoice),
    Tabs(TabLayout),
    Icons,
    DarkPages,
    Language,
    Done,
}

/// The tab layouts the card offers.
const TAB_CHOICES: [TabLayout; 2] = [TabLayout::Sidebar, TabLayout::OneLine];

/// The card's place in a window of `size`, centred.
pub fn card(size: (f32, f32)) -> Area {
    let w = CARD_W.min(size.0 - 2.0 * PAD).max(0.0);
    let h = CARD_H.min(size.1 - 2.0 * PAD).max(0.0);
    Area::new((size.0 - w) / 2.0, (size.1 - h) / 2.0, w, h)
}

/// The gap between a group's bottom edge and the next group's caption.
const GROUP_GAP: f32 = 16.0;
/// A caption's height, and the space between it and its group's top edge.
const CAPTION_SPACE: f32 = 22.0;

/// The boxes of the three groups, top to bottom: appearance, tabs, language.
/// Each caption sits `GROUP_GAP` below the group above it.
fn groups(c: Area) -> [Area; 3] {
    let x = c.x + PAD;
    let w = c.w - 2.0 * PAD;
    let first = c.y + HEADER + 30.0;
    let second = first + TILES + ROW + GROUP_GAP + CAPTION_SPACE;
    let third = second + TILES + ROW + GROUP_GAP + CAPTION_SPACE;
    [
        Area::new(x, first, w, TILES + ROW),
        Area::new(x, second, w, TILES + ROW),
        Area::new(x, third, w, ROW),
    ]
}

/// The tiles of a group's top row: `count` of them, spread across the box.
fn tile_row(group: Area, count: usize) -> Vec<Area> {
    let avail = group.w - 2.0 * TILE_GAP;
    let w = (avail - TILE_GAP * (count.max(1) - 1) as f32) / count.max(1) as f32;
    (0..count)
        .map(|i| Area::new(group.x + TILE_GAP + i as f32 * (w + TILE_GAP), group.y + TILE_GAP, w, TILE_H))
        .collect()
}

fn done_button(c: Area) -> Area {
    Area::new(c.right() - PAD - 84.0, c.y + 14.0, 84.0, 30.0)
}

/// The settings title: centred on the same line as the Done button.
fn title_area(c: Area) -> Area {
    let done = done_button(c);
    Area::new(c.x + 24.0, done.y, done.x - c.x - 24.0 - 8.0, done.h)
}

/// The row under the theme tiles that sets whether pages prefer a dark scheme.
fn dark_row(appearance: Area) -> Area {
    Area::new(appearance.x, appearance.y + TILES, appearance.w, ROW)
}

/// The switch of the site icons row, and the language dropdown.
fn switch(row: Area) -> Area {
    Area::new(row.right() - 16.0 - 40.0, row.y + (ROW - 22.0) / 2.0, 40.0, 22.0)
}

fn dropdown(row: Area) -> Area {
    Area::new(row.right() - 16.0 - 160.0, row.y + (ROW - 30.0) / 2.0, 160.0, 30.0)
}

/// Every control of the card with its area, in focus order.
pub fn items(size: (f32, f32)) -> Vec<(Area, Item)> {
    let c = card(size);
    let [appearance, tabs, language] = groups(c);
    let mut out = Vec::new();
    for (area, choice) in tile_row(appearance, 3).into_iter().zip([ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]) {
        out.push((area, Item::Theme(choice)));
    }
    for (area, layout) in tile_row(tabs, TAB_CHOICES.len()).into_iter().zip(TAB_CHOICES) {
        out.push((area, Item::Tabs(layout)));
    }
    let icons_row = Area::new(tabs.x, tabs.y + TILES, tabs.w, ROW);
    out.push((icons_row, Item::Icons));
    out.push((dark_row(appearance), Item::DarkPages));
    out.push((Area::new(language.x, language.y, language.w, ROW), Item::Language));
    out.push((done_button(c), Item::Done));
    out
}

/// The control under `point`, if any.
pub fn item_at(size: (f32, f32), point: (f32, f32)) -> Option<Item> {
    items(size).into_iter().find(|(a, _)| a.contains(point)).map(|(_, item)| item)
}

/// Whether `point` is on the card itself.
pub fn card_contains(size: (f32, f32), point: (f32, f32)) -> bool {
    card(size).contains(point)
}

/// Where the language menu opens: under its dropdown.
pub fn language_menu_at(size: (f32, f32)) -> (f32, f32) {
    let c = card(size);
    let row = groups(c)[2];
    let d = dropdown(row);
    (d.x, d.bottom() + 4.0)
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
    let bold = Font::new(shell.lang.font_family(), 15.0).weight(FontWeight::Bold);
    let caption = Font::new(shell.lang.font_family(), 11.0).weight(FontWeight::Bold);
    let small = Font::new(shell.lang.font_family(), 12.0);
    draw::fill(ctx, Area::new(0.0, 0.0, size.0, size.1), theme.dimming)?;
    let c = card(size);
    draw::shadow(ctx, c, POPUP_RADIUS, theme.shadow)?;
    draw::round(ctx, c, POPUP_RADIUS, theme.surface)?;
    draw::round_outline(ctx, c, POPUP_RADIUS, 1.0, theme.border)?;
    draw::label(ctx, shell.lang.text(Text::SettingsTitle), title_area(c), &bold, theme.text)?;

    let done = done_button(c);
    let hot = hovered == Some(Item::Done);
    draw::round(ctx, done, RADIUS, if hot { theme.hover } else { theme.field })?;
    draw::centred(ctx, shell.lang.text(Text::SettingsDone), done, &small, theme.text)?;

    let [appearance, tabs, language] = groups(c);
    let captions = [
        (Text::GroupAppearance, appearance),
        (Text::GroupTabs, tabs),
        (Text::GroupLanguage, language),
    ];
    for (text, group) in captions {
        draw::text(ctx, shell.lang.text(text), group.x + 4.0, group.y - 22.0, &caption, theme.dim)?;
        draw::round(ctx, group, RADIUS, theme.raised)?;
        draw::round_outline(ctx, group, RADIUS, 1.0, theme.border)?;
    }

    let current = shell.registry.borrow().settings().theme;
    let choices = [
        (ThemeChoice::System, Text::ThemeSystem),
        (ThemeChoice::Light, Text::ThemeLight),
        (ThemeChoice::Dark, Text::ThemeDark),
    ];
    for (area, (choice, text)) in tile_row(appearance, 3).into_iter().zip(choices) {
        let item = Item::Theme(choice);
        tile(ctx, area, hovered == Some(item), current == choice, Kind::Theme(choice), shell.lang.text(text), &small, theme)?;
    }

    let layout = shell.registry.borrow().settings().tabs;
    let tab_names = [(TabLayout::Sidebar, Text::TabsSidebar), (TabLayout::OneLine, Text::TabsOneLine)];
    for (area, layout_choice) in tile_row(tabs, TAB_CHOICES.len()).into_iter().zip(TAB_CHOICES) {
        let text = tab_names.iter().find(|(l, _)| *l == layout_choice).map_or(Text::TabsSidebar, |(_, t)| *t);
        let item = Item::Tabs(layout_choice);
        tile(ctx, area, hovered == Some(item), layout == layout_choice, Kind::Tabs(layout_choice), shell.lang.text(text), &small, theme)?;
    }

    let dark = dark_row(appearance);
    if hovered == Some(Item::DarkPages) {
        draw::round(ctx, dark, RADIUS, theme.hover)?;
    }
    let dark_on = shell.registry.borrow().settings().dark_pages;
    text_pair(ctx, dark, shell.lang.text(Text::DarkPages), shell.lang.text(Text::DarkPagesNote), ui, &small, theme)?;
    toggle(ctx, switch(dark), dark_on, theme)?;

    let icons_row = Area::new(tabs.x, tabs.y + TILES, tabs.w, ROW);
    if hovered == Some(Item::Icons) {
        draw::round(ctx, icons_row, RADIUS, theme.hover)?;
    }
    let on = shell.registry.borrow().settings().show_icons;
    text_pair(ctx, icons_row, shell.lang.text(Text::ShowIcons), shell.lang.text(Text::ShowIconsNote), ui, &small, theme)?;
    toggle(ctx, switch(icons_row), on, theme)?;

    let language_row = Area::new(language.x, language.y, language.w, ROW);
    if hovered == Some(Item::Language) {
        draw::round(ctx, language_row, RADIUS, theme.hover)?;
    }
    text_pair(ctx, language_row, shell.lang.text(Text::LanguageName), shell.lang.text(Text::LanguageNote), ui, &small, theme)?;
    let d = dropdown(language_row);
    draw::round(ctx, d, 7.0, theme.field)?;
    draw::round_outline(ctx, d, 7.0, 1.0, theme.border)?;
    let name = match shell.registry.borrow().settings().language {
        LanguageChoice::System => Text::LangSystem,
        LanguageChoice::English => Text::LangEnglish,
        LanguageChoice::Korean => Text::LangKorean,
    };
    draw::label(ctx, shell.lang.text(name), Area::new(d.x + 12.0, d.y, d.w - 40.0, d.h), ui, theme.text)?;
    icons::draw(ctx, Area::new(d.right() - 24.0, d.y + (d.h - icons::SIZE) / 2.0, icons::SIZE, icons::SIZE), Icon::ChevronDown, theme.dim)?;
    Ok(())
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
    // The name and the note as one block, centred on the control's middle line.
    draw::text(ctx, name, row.x + 16.0, row.y + 10.0, ui, theme.text)?;
    draw::text(ctx, note, row.x + 16.0, row.y + 30.0, small, theme.dim)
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
    if hot {
        draw::round(ctx, area, RADIUS, theme.hover)?;
    }
    let picture = Area::new(area.x + (area.w - THUMB_W) / 2.0, area.y + 8.0, THUMB_W, THUMB_H);
    thumb(ctx, picture, kind, theme)?;
    draw::centred(ctx, name, Area::new(area.x, area.y + 68.0, area.w, 18.0), small, if selected { theme.text } else { theme.dim })?;
    if selected {
        // The ring goes round the picture, not the whole choice.
        let ring = Area::new(picture.x - 3.0, picture.y - 3.0, picture.w + 6.0, picture.h + 6.0);
        draw::round_outline(ctx, ring, RADIUS, FOCUS_RING, theme.accent)?;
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
        // The dock picture comes with the Layout section.
        Kind::Tabs(TabLayout::Dock) => fill_window(ctx, inner, theme, false)?,
        Kind::Tabs(TabLayout::OneLine) => {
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
