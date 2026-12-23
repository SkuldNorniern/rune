//! A small context menu drawn on the canvas.
//!
//! It stays inside the sidebar: the page area may be covered by a native
//! web view, which would draw over anything the canvas puts there.

use aurea::AureaResult;
use aurea::render::{DrawingContext, Font};

use super::Request;
use super::draw::{self, Area, POPUP_RADIUS, RADIUS, Theme};
use crate::app::Command;

const ITEM: f32 = 32.0;
/// A separator between groups takes this much height, not a whole row.
const SEPARATOR: f32 = 9.0;
const WIDTH: f32 = 216.0;
const PAD: f32 = 4.0;
/// Marks a checked item. Labels that start with it get a check column; the rest of the label is the item's text.
pub const CHECK: &str = "\u{2713} ";
/// Splits an item's label from its shortcut: `Label\tShortcut`.
const SHORTCUT_SEPARATOR: char = '\t';

/// What picking an item does.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuAction {
    Command(Command),
    Window(Request),
    /// Make a profile and give it to the current workspace.
    NewProfile,
    /// Open a field to rename something.
    Rename(super::RenameTarget),
    Download(u64, DownloadAction),
    /// Put text on the clipboard.
    Copy(String),
    /// Use this language everywhere.
    SetLanguage(crate::storage::settings::LanguageChoice),
    SetSitesEdge(crate::storage::settings::Edge),
    SetBarEdge(crate::storage::settings::Edge),
    /// Use this colour theme.
    SetTheme(crate::storage::settings::ThemeChoice),
    /// Does a keyboard shortcut's action, as if its key were pressed.
    Run(crate::browser::shortcuts::Shortcut),
    /// Opens a remembered page in the selected tab.
    Open(String),
    /// Show or hide site icons in tabs.
    ToggleSiteIcons,
    /// Choose option `index` of the page's open `<select>`.
    SelectOption(usize),
    /// A `<select>` option that cannot be chosen: shown greyed out.
    SelectDisabled,
    /// The label of an `<optgroup>`: a heading row, not an option.
    SelectGroup,
    /// A line between groups of items; never chosen.
    Separator,
}

/// What to do with a listed download.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DownloadAction {
    Open,
    Reveal,
    Remove,
}

pub struct Menu {
    at: (f32, f32),
    items: Vec<(String, MenuAction)>,
    /// Opened over the page: placed at the pointer instead of in the sidebar.
    anchored: bool,
    /// The item the keyboard is on.
    highlight: Option<usize>,
}

impl Menu {
    /// `None` when there is nothing to offer.
    pub fn new(at: (f32, f32), items: Vec<(String, MenuAction)>) -> Option<Self> {
        (!items.is_empty()).then_some(Self { at, items, anchored: false, highlight: None })
    }

    /// A menu that opens at the pointer, for the page.
    pub fn anchored(at: (f32, f32), items: Vec<(String, MenuAction)>) -> Option<Self> {
        (!items.is_empty()).then_some(Self { at, items, anchored: true, highlight: None })
    }

    pub fn area(&self, size: (f32, f32)) -> Area {
        let h = self.height_of(self.items.len()) + 2.0 * PAD;
        let y = self.at.1.min(size.1 - h - 4.0).max(4.0);
        let x = if self.anchored || super::dock::active() {
            self.at.0.min(size.0 - WIDTH - 4.0).max(4.0)
        } else {
            8.0
        };
        Area::new(x, y, WIDTH, h)
    }

    /// Height of the first `count` items.
    fn height_of(&self, count: usize) -> f32 {
        self.items.iter().take(count).map(|(_, action)| match action {
            MenuAction::Separator => SEPARATOR,
            _ => ITEM,
        }).sum()
    }

    fn item(&self, size: (f32, f32), index: usize) -> Area {
        let a = self.area(size);
        let top = a.y + PAD + self.height_of(index);
        let h = if matches!(self.items.get(index), Some((_, MenuAction::Separator))) { SEPARATOR } else { ITEM };
        Area::new(a.x + PAD, top, a.w - 2.0 * PAD, h)
    }

    pub fn item_at(&self, size: (f32, f32), point: (f32, f32)) -> Option<usize> {
        (0..self.items.len()).find(|&i| self.item(size, i).contains(point))
    }

    pub fn labels(&self) -> Vec<&str> {
        self.items.iter().map(|(label, _)| label.as_str()).collect()
    }

    pub fn highlight(&self) -> Option<usize> {
        self.highlight
    }

    pub fn set_highlight(&mut self, index: Option<usize>) {
        self.highlight = index.filter(|&i| i < self.items.len());
    }

    /// Whether item `index` is a heading or a disabled option, which the pointer and keyboard skip.
    pub fn is_inert(&self, index: usize) -> bool {
        matches!(
            self.items.get(index),
            Some((_, MenuAction::SelectDisabled | MenuAction::SelectGroup | MenuAction::Separator))
        )
    }

    /// Moves the highlight by `step` choosable items, stopping at either end.
    pub fn move_highlight(&mut self, step: isize) {
        let last = self.items.len() as isize - 1;
        let mut at = self.highlight.map_or(if step > 0 { -1 } else { last + 1 }, |i| i as isize);
        loop {
            at += step;
            if at < 0 || at > last {
                return;
            }
            if !self.is_inert(at as usize) {
                self.highlight = Some(at as usize);
                return;
            }
        }
    }

    /// The centre of item `index` on a window of `size`.
    /// The centre of item `index`, for tests that aim at it.
    #[cfg(test)]
    pub fn item_center(&self, size: (f32, f32), index: usize) -> (f32, f32) {
        let area = self.item(size, index);
        (area.x + area.w / 2.0, area.y + area.h / 2.0)
    }

    /// The action of the item at `point`, if any.
    pub fn pick(&self, size: (f32, f32), point: (f32, f32)) -> Option<MenuAction> {
        let index = self.item_at(size, point)?;
        self.items.get(index).map(|(_, action)| action.clone())
    }

    /// `shown` eases from 0 when the menu opens to 1: it fades in and
    /// drops into place.
    pub fn draw(
        &self,
        ctx: &mut dyn DrawingContext,
        size: (f32, f32),
        mouse: (f32, f32),
        font: &Font,
        shown: f32,
        theme: &Theme,
    ) -> AureaResult<()> {
        let rest = self.area(size);
        let a = Area::new(rest.x, rest.y - (1.0 - shown) * 6.0, rest.w, rest.h);
        let fade = |c| draw::mix(theme.surface, c, shown);
        draw::shadow(ctx, a, POPUP_RADIUS, theme.shadow)?;
        draw::round(ctx, a, POPUP_RADIUS, fade(theme.raised))?;
        draw::round_outline(ctx, a, POPUP_RADIUS, 1.0, fade(theme.border))?;
        let hovered = self.item_at(size, mouse).or(self.highlight).filter(|&i| !self.is_inert(i));
        // Every label lines up after the check column when any item in the menu is checkable.
        let check_column = self.items.iter().any(|(label, _)| label.starts_with(CHECK));
        let lead = if check_column { 28.0 } else { 10.0 };
        for (i, (label, action)) in self.items.iter().enumerate() {
            let item = self.item(size, i);
            let item = Area::new(item.x, item.y - (1.0 - shown) * 6.0, item.w, item.h);
            if matches!(action, MenuAction::Separator) {
                let line = Area::new(item.x + 10.0, item.y + item.h / 2.0, item.w - 20.0, 1.0);
                draw::fill(ctx, line, fade(theme.border))?;
                continue;
            }
            if hovered == Some(i) {
                draw::round(ctx, item, RADIUS, fade(theme.hover))?;
            }
            let ink = match action {
                MenuAction::SelectGroup => theme.dim,
                MenuAction::SelectDisabled => theme.faint,
                _ => theme.text,
            };
            let (checked, body) = match label.strip_prefix(CHECK) {
                Some(rest) => (true, rest),
                None => (false, label.as_str()),
            };
            if checked {
                let mark = Area::new(item.x + 8.0, item.y, 16.0, item.h);
                draw::label(ctx, "\u{2713}", mark, font, fade(ink))?;
            }
            let (name, shortcut) = match body.split_once(SHORTCUT_SEPARATOR) {
                Some((name, shortcut)) => (name, shortcut),
                None => (body, ""),
            };
            // The shortcut sits at the right edge, dim; the name is cut before it.
            let shortcut_w = if shortcut.is_empty() { 0.0 } else { ctx.measure_text(shortcut, font)?.width };
            let gap = if shortcut.is_empty() { 0.0 } else { 16.0 };
            let text = Area::new(item.x + lead, item.y, item.w - lead - 10.0 - shortcut_w - gap, item.h);
            draw::label(ctx, name, text, font, fade(ink))?;
            if !shortcut.is_empty() {
                let x = item.x + item.w - 10.0 - shortcut_w;
                let y = item.y + (item.h - font.size) / 2.0;
                draw::text(ctx, shortcut, x, y, font, fade(theme.faint))?;
            }
        }
        Ok(())
    }
}
