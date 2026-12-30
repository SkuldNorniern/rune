//! Geometry of the dock: the site icons and the address bar on the window edges.
//! Pure functions only; drawing and input read these rectangles.

use std::cell::Cell;

use super::draw::Area;
use crate::browser::TabId;
use crate::storage::settings::{BarStyle, Edge, Place, Settings, ToolsSide};

/// A horizontal strip's thickness, and a vertical strip's width.
pub const BAR_THICK: f32 = 52.0;
pub const RAIL_THICK: f32 = 56.0;
/// One site cell, a square.
pub const CELL: f32 = 42.0;
/// A button of the bar.
const BUTTON: f32 = 32.0;
/// Space between neighbours in a strip.
const GAP: f32 = 4.0;
/// Space between a strip's buttons and the strip's own edge.
const PAD: f32 = 8.0;
/// Gap between two buttons that belong together.
const TIGHT: f32 = 2.0;
/// The room the address keeps in a fused horizontal bar before the sites scroll: 320 px on
/// a bar 800 px or wider, else 40% of the bar.
pub fn address_min(bar_w: f32) -> f32 {
    if bar_w >= 800.0 { 320.0 } else { 0.4 * bar_w }
}
/// A floating part's margin from the window edge: sites 12 px, the bar 16 px.
pub const SITES_MARGIN: f32 = 12.0;
pub const BAR_MARGIN: f32 = 12.0;
/// Gap between two floating islands, and between an island and the window buttons.
const FLOAT_GAP: f32 = 8.0;
const CAPTION_GAP: f32 = 8.0;
/// The window buttons: their island when floating, their band at the top right when fixed.
pub const CAPTION_MARGIN: f32 = 8.0;
pub const CAPTION_ISLAND_H: f32 = 34.0;
pub const CAPTION_BAND: f32 = 44.0;
/// The longest a floating part gets along its edge.
pub const FLOAT_MAX: f32 = 980.0;
/// The memory notice card: its height and its widest.
pub const NOTICE_H: f32 = 40.0;
pub const NOTICE_MAX_W: f32 = 520.0;
/// The margin of a card from the window's edge.
pub const CARD_INSET: f32 = 12.0;
/// The least height and width the developer tools are shown in, and the share of the room they
/// take at most.
const TOOLS_MIN_H: f32 = 110.0;
const TOOLS_MIN_W: f32 = 240.0;
const TOOLS_SHARE: f32 = 0.7;
const NOTICE_PAD: f32 = 12.0;
const NOTICE_ICON: f32 = 16.0;
const NOTICE_RELOAD_W: f32 = 84.0;
const NOTICE_BUTTON_H: f32 = 28.0;
const NOTICE_CLOSE: f32 = 24.0;

/// A control of the dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Back,
    Forward,
    Reload,
    /// The address field; a search button on a vertical edge.
    Address,
    Downloads,
    Menu,
    /// Opens a new tab.
    Plus,
    /// The strip of site cells; its cells come from `site_cells`.
    Sites,
    /// One site cell, by its place in the strip.
    Site(usize),
}

/// The rectangles of the dock in a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The strip holding the site icons. Equal to `bar` when fused.
    pub sites: Area,
    /// The strip holding the address bar.
    pub bar: Area,
    /// Where the page goes: the rest of the window when fixed, all of it when floating.
    pub page: Area,
    /// Where the page is painted: `page`, and what is under a floating card beside it.
    pub ground: Area,
    /// Whether both parts share one strip on the same edge.
    pub fused: bool,
    /// The window buttons: an island when floating, the top right band when fixed.
    pub caption: Area,
    /// The memory notice's card or strip, when shown.
    pub notice: Option<Area>,
    /// The developer tools' card or strip, when shown.
    pub console: Option<Area>,
    /// The part of the page free of the notice and the console: where panels and the find bar go.
    pub room: Area,
}

/// Which cards the window shows over the page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// A site panel is open: its room is kept clear of the console.
    pub panel: bool,
    pub notice: bool,
    /// The developer tools: their side, and the room they want there.
    pub console: Option<(ToolsSide, u32)>,
}

pub const fn is_vertical(edge: Edge) -> bool {
    matches!(edge, Edge::Left | Edge::Right)
}

const fn thickness(edge: Edge) -> f32 {
    if is_vertical(edge) { RAIL_THICK } else { BAR_THICK }
}

/// Whether the sites are a wide list with the names of pages.
pub fn wide(settings: &Settings) -> bool {
    settings.sites_names && is_vertical(settings.sites_edge)
}

/// Whether the sites and the bar share one strip: the same edge, in the same style.
pub fn shares_strip(settings: &Settings) -> bool {
    settings.sites_edge == settings.bar_edge && settings.sites_style == settings.bar_style && !wide(settings)
}

/// The parts of the dock hidden while the page scrolls down.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hidden {
    pub sites: bool,
    pub bar: bool,
}

impl Hidden {
    /// The parts that hide when asked to; a shared strip hides as the bar does.
    pub fn of(settings: &Settings, scrolled: bool) -> Self {
        let bar = scrolled && settings.hide_on_scroll;
        Self { bar, sites: if shares_strip(settings) { bar } else { scrolled && settings.sites_hide } }
    }
}

/// Whether the window buttons get an island of their own: no part is fixed.
fn caption_floats(settings: &Settings) -> bool {
    settings.bar_style == BarStyle::Floating && settings.sites_style == BarStyle::Floating
}

/// Cuts a strip off `rest` at `edge`, and shrinks `rest` by the strip and `gap`.
fn take(rest: &mut Area, edge: Edge, thick: f32, gap: f32) -> Area {
    let strip = match edge {
        Edge::Left => Area::new(rest.x, rest.y, thick, rest.h),
        Edge::Right => Area::new(rest.right() - thick, rest.y, thick, rest.h),
        Edge::Top => Area::new(rest.x, rest.y, rest.w, thick),
        Edge::Bottom => Area::new(rest.x, rest.bottom() - thick, rest.w, thick),
    };
    match edge {
        Edge::Left => {
            rest.x += thick + gap;
            rest.w -= thick + gap;
        }
        Edge::Right => rest.w -= thick + gap,
        Edge::Top => {
            rest.y += thick + gap;
            rest.h -= thick + gap;
        }
        Edge::Bottom => rest.h -= thick + gap,
    }
    strip
}

/// A floating island at `edge` inside `rest`, `margin` from the window's edges. Along the edge
/// it is the natural length capped by the room, placed at the start, middle or end of the room.
/// The room runs from the neighbouring island (or the window's edge) to the other one, and clear
/// of the window buttons' island `caption`. A sites island with `cells` ends after its last
/// whole cell and its plus, never short of them.
#[allow(clippy::too_many_arguments)]
fn float(rest: &mut Area, window: Area, edge: Edge, thick: f32, natural: f32, place: Place, margin: f32, caption: Area, cells: bool) -> Area {
    // Only a strip above it keeps an island clear of the window buttons without more room.
    let beside_caption = caption.w > 0.0 && rest.y < caption.bottom();
    let strip = match edge {
        Edge::Left | Edge::Right => {
            let top = if edge == Edge::Right && beside_caption {
                caption.bottom() + CAPTION_GAP
            } else {
                rest.y + if rest.y > window.y + 0.5 { 0.0 } else { margin }
            };
            let bottom = rest.bottom() - if rest.bottom() < window.bottom() - 0.5 { 0.0 } else { margin };
            let room = (bottom - top).max(0.0);
            let len = fit(natural.min(FLOAT_MAX).min(room), cells);
            let offset = along_offset(room, len, place);
            let x = if edge == Edge::Left { rest.x + margin } else { rest.right() - margin - thick };
            Area::new(x, top + offset, thick, len)
        }
        Edge::Top | Edge::Bottom => {
            let start = rest.x + if rest.x > window.x + 0.5 { 0.0 } else { margin };
            let mut end = rest.right() - if rest.right() < window.right() - 0.5 { 0.0 } else { margin };
            if edge == Edge::Top && beside_caption {
                end = end.min(caption.x - CAPTION_GAP);
            }
            let room = (end - start).max(0.0);
            let len = fit(natural.min(FLOAT_MAX).min(room), cells);
            let offset = along_offset(room, len, place);
            let y = if edge == Edge::Top { rest.y + margin } else { rest.bottom() - margin - thick };
            Area::new(start + offset, y, len, thick)
        }
    };
    take(rest, edge, thick, margin + FLOAT_GAP);
    strip
}

/// `len` as it is, or for a sites island cut down to the plus and the whole cells above it.
fn fit(len: f32, cells: bool) -> f32 {
    if cells {
        2.0 * PAD + CELL + whole_cells((len - 2.0 * PAD - CELL).max(0.0))
    } else {
        len
    }
}

fn along_offset(room: f32, len: f32, place: Place) -> f32 {
    match place {
        Place::Start => 0.0,
        Place::Middle => (room - len) / 2.0,
        Place::End => room - len,
    }
}

/// The natural length of a strip of `count` site cells, with the plus cell and padding.
fn sites_natural(count: usize) -> f32 {
    (count + 1) as f32 * CELL + 2.0 * PAD
}

/// The rectangles of the dock for a window of `size`, with `sites` site icons and the
/// window buttons `captions` wide, and no notice or console.
#[cfg(test)]
pub fn frame(size: (f32, f32), settings: &Settings, sites: usize, captions: f32) -> Frame {
    frame_shown(size, settings, sites, captions, Shown::default())
}

/// The cards over the page and the room left for the rest.
pub struct Cards {
    pub page: Area,
    pub ground: Area,
    pub notice: Option<Area>,
    pub console: Option<Area>,
    pub room: Area,
}

/// The cards of a page area with no dock: strips at its top and bottom.
pub fn cards_in(page: Area, shown: Shown) -> Cards {
    cards(page, page, false, Area::new(0.0, 0.0, 0.0, 0.0), shown, 0.0)
}

/// Places the cards. `base` is what the dock leaves: floating, the window less the islands
/// (the page still covers the window); fixed, the page. Floating cards sit inset from the
/// window and the islands, clear of the window buttons' island. Fixed ones are strips at the
/// page's top and bottom, and the page gives them up.
fn cards(window: Area, base: Area, floating: bool, caption: Area, shown: Shown, reserve: f32) -> Cards {
    if floating {
        let mut free = base;
        if caption.w > 0.0 {
            let top = caption.bottom() + FLOAT_GAP;
            if free.y < top {
                free.h = (free.bottom() - top).max(0.0);
                free.y = top;
            }
        }
        let side = |near: bool| if near { FLOAT_GAP } else { CARD_INSET };
        let left = side(free.x > window.x + 0.5);
        let right = side(free.right() < window.right() - 0.5);
        let top = side(free.y > window.y + 0.5);
        let bottom = side(free.bottom() < window.bottom() - 0.5);
        let inner = Area::new(free.x + left, free.y + top, (free.w - left - right).max(0.0), (free.h - top - bottom).max(0.0));
        if let Some((card, rest)) = tools_beside(shown, inner, FLOAT_GAP) {
            let notice = shown.notice.then(|| notice_card(rest, 0.0));
            let top = notice.map_or(rest.y, |n| n.bottom() + FLOAT_GAP);
            let room = Area::new(rest.x, top, rest.w, (rest.bottom() - top).max(0.0));
            // The page ends where the card starts, and goes on under the islands elsewhere.
            let page = if card.x > rest.x {
                Area::new(window.x, window.y, card.x - FLOAT_GAP - window.x, window.h)
            } else {
                Area::new(rest.x, window.y, window.right() - rest.x, window.h)
            };
            return Cards { page, ground: window, notice, console: Some(card), room };
        }
        let notice = shown.notice.then(|| notice_card(inner, 0.0));
        let top_room = notice.map_or(inner.y, |n| n.bottom() + FLOAT_GAP);
        let console = tools_height(shown, inner.bottom() - top_room, reserve).map(|h| Area::new(inner.x, inner.bottom() - h, inner.w, h));
        let bottom_room = console.map_or(inner.bottom(), |c| c.y - FLOAT_GAP);
        let room = Area::new(inner.x, top_room, inner.w, (bottom_room - top_room).max(0.0));
        let page_bottom = console.map_or(window.bottom(), |c| c.y - FLOAT_GAP);
        let page = Area::new(window.x, window.y, window.w, (page_bottom - window.y).max(0.0));
        return Cards { page, ground: window, notice, console, room };
    }
    // Fixed: the page is not pushed by the notice; the card floats at the page's top, below the
    // window buttons' band. The console keeps its strip at the page's bottom.
    let mut region = base;
    if caption.w > 0.0 && caption.bottom() > region.y {
        region.h = (region.bottom() - caption.bottom()).max(0.0);
        region.y = caption.bottom();
    }
    if let Some((card, rest)) = tools_beside(shown, region, 0.0) {
        let notice = shown.notice.then(|| notice_card(rest, CARD_INSET));
        let top = notice.map_or(rest.y, |n| n.bottom() + FLOAT_GAP);
        let room = Area::new(rest.x, top, rest.w, (rest.bottom() - top).max(0.0));
        let page = Area::new(rest.x, base.y, rest.w, base.h);
        return Cards { page, ground: page, notice, console: Some(card), room };
    }
    let notice = shown.notice.then(|| notice_card(region, CARD_INSET));
    let top_room = notice.map_or(region.y, |n| n.bottom() + FLOAT_GAP).max(region.y);
    let mut page = base;
    let console = tools_height(shown, base.bottom() - top_room, reserve).map(|h| {
        page.h -= h;
        Area::new(page.x, page.bottom(), page.w, h)
    });
    let room = Area::new(page.x, top_room, page.w, (page.bottom() - top_room).max(0.0));
    Cards { page, ground: page, notice, console, room }
}

/// The height of developer tools at the bottom in `avail` px of room, keeping `reserve` px for a
/// panel; none when that is too short to read.
fn tools_height(shown: Shown, avail: f32, reserve: f32) -> Option<f32> {
    let (_, wanted) = shown.console.filter(|(side, _)| *side == ToolsSide::Bottom)?;
    let h = (wanted as f32).max(TOOLS_MIN_H).min((avail - reserve) * TOOLS_SHARE).round();
    (h >= TOOLS_MIN_H).then_some(h)
}

/// Cuts the developer tools' part off the side of `room`: the card, and what is left.
fn tools_beside(shown: Shown, room: Area, gap: f32) -> Option<(Area, Area)> {
    let (side, wanted) = shown.console.filter(|(side, _)| *side != ToolsSide::Bottom)?;
    let w = (wanted as f32).max(TOOLS_MIN_W).min(room.w * TOOLS_SHARE).round();
    if w < TOOLS_MIN_W || room.h < TOOLS_MIN_H {
        return None;
    }
    let left = room.w - w - gap;
    Some(if side == ToolsSide::Left {
        (Area::new(room.x, room.y, w, room.h), Area::new(room.x + w + gap, room.y, left, room.h))
    } else {
        (Area::new(room.right() - w, room.y, w, room.h), Area::new(room.x, room.y, left, room.h))
    })
}

/// The room a horizontal site panel needs above or below the sites, kept clear of the console.
fn panel_reserve(settings: &Settings, shown: Shown) -> f32 {
    if shown.panel && !is_vertical(settings.sites_edge) { PAGE_CARD_H + 2.0 * PANEL_PAD + FLOAT_GAP } else { 0.0 }
}

/// The notice card: centred in `region` at its top, `top` below it, and at most NOTICE_MAX_W wide.
fn notice_card(region: Area, top: f32) -> Area {
    let w = (region.w - 2.0 * CARD_INSET).clamp(0.0, NOTICE_MAX_W);
    let h = NOTICE_H.min((region.h - top).max(0.0));
    Area::new(region.x + (region.w - w) / 2.0, region.y + top, w, h)
}

/// The frame with its cards placed in the room the dock leaves.
fn with_cards(frame: Frame, window: Area, base: Area, floating: bool, shown: Shown, reserve: f32) -> Frame {
    let c = cards(window, base, floating, frame.caption, shown, reserve);
    Frame { page: c.page, ground: c.ground, notice: c.notice, console: c.console, room: c.room, ..frame }
}

/// The rectangles of the dock for a window of `size`, with the cards `shown`.
#[cfg(test)]
pub fn frame_shown(size: (f32, f32), settings: &Settings, sites: usize, captions: f32, shown: Shown) -> Frame {
    frame_hiding(size, settings, sites, captions, shown, Hidden::default())
}

/// The same with some parts hidden; a hidden part is empty and its room goes to the page.
fn frame_hiding(size: (f32, f32), settings: &Settings, sites: usize, captions: f32, shown: Shown, hidden: Hidden) -> Frame {
    struct Part {
        sites: bool,
        edge: Edge,
        thick: f32,
        floating: bool,
    }
    let (w, h) = size;
    let reserve = panel_reserve(settings, shown);
    let window = Area::new(0.0, 0.0, w, h);
    let fused = shares_strip(settings);
    let caption = if captions <= 0.0 {
        Area::new(w, 0.0, 0.0, 0.0)
    } else if caption_floats(settings) {
        Area::new(w - CAPTION_MARGIN - captions, CAPTION_MARGIN, captions, CAPTION_ISLAND_H)
    } else {
        Area::new(w - captions, 0.0, captions, CAPTION_BAND)
    };
    let mut parts = Vec::with_capacity(2);
    if !fused && !hidden.sites {
        let thick = if wide(settings) { (settings.sidebar_width as f32).min(w * 0.4) } else { thickness(settings.sites_edge) };
        parts.push(Part { sites: true, edge: settings.sites_edge, thick, floating: settings.sites_style == BarStyle::Floating });
    }
    if !hidden.bar {
        parts.push(Part { sites: false, edge: settings.bar_edge, thick: thickness(settings.bar_edge), floating: settings.bar_style == BarStyle::Floating });
    }
    // Fixed strips take their room first. Vertical edges are cut before horizontal ones, so a
    // horizontal strip never runs under a column.
    parts.sort_by_key(|p| (p.floating, !is_vertical(p.edge)));
    let none = Area::new(0.0, 0.0, 0.0, 0.0);
    let (mut sites_strip, mut bar_strip) = (none, none);
    let mut rest = window;
    // The room the fixed strips leave: the page's, with the islands over it.
    let mut base = window;
    for part in &parts {
        let strip = if part.floating {
            let (natural, place, margin) = if part.sites {
                (sites_natural(sites), settings.sites_place, SITES_MARGIN)
            } else {
                (FLOAT_MAX, settings.bar_place, BAR_MARGIN)
            };
            float(&mut rest, base, part.edge, part.thick, natural, place, margin, caption, part.sites)
        } else {
            let strip = fixed_strip(&mut rest, part.edge, part.thick, caption);
            base = rest;
            strip
        };
        if part.sites {
            sites_strip = strip;
        } else {
            bar_strip = strip;
        }
    }
    if fused {
        sites_strip = bar_strip;
    }
    let floating = hidden != Hidden::default() || parts.iter().any(|p| p.floating);
    let frame = Frame { sites: sites_strip, bar: bar_strip, page: base, ground: base, fused, caption, notice: None, console: None, room: rest };
    with_cards(frame, base, rest, floating, shown, reserve)
}

/// A fixed strip at `edge`; it keeps clear of the window buttons' band in the top right.
fn fixed_strip(rest: &mut Area, edge: Edge, thick: f32, caption: Area) -> Area {
    let mut strip = take(rest, edge, thick, 0.0);
    if caption.w > 0.0 && strip.y < caption.bottom() {
        if edge == Edge::Top {
            strip.w = (caption.x - strip.x).min(strip.w).max(0.0);
        }
        if edge == Edge::Right {
            let cut = caption.bottom() - strip.y;
            strip.y = caption.bottom();
            strip.h = (strip.h - cut).max(0.0);
        }
    }
    strip
}

/// What the dock shows now. Set by the window before each frame and each click, so the
/// geometry in `view::layout` and `Hits` follows the settings and the tabs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    pub settings: Settings,
    /// Site cells: one per host.
    pub sites: usize,
    pub downloads: bool,
    /// How far the site cells are scrolled, in pixels.
    pub scroll: f32,
    /// The window buttons' width; zero where the system draws none.
    pub captions: f32,
    /// The parts hidden while the page scrolls down.
    pub hidden: Hidden,
    /// How far the open site's page cards are scrolled, in pixels.
    pub page_scroll: f32,
    /// The notice and the console.
    pub shown: Shown,
}

thread_local! {
    static STATE: Cell<Option<State>> = const { Cell::new(None) };
}

/// Sets what the dock shows; `None` while another layout is shown.
pub fn set_state(state: Option<State>) {
    STATE.with(|s| s.set(state));
}

pub fn state() -> Option<State> {
    STATE.with(Cell::get)
}

/// Whether `point` is at an edge with a hidden part, close enough to bring it back.
pub fn near_edge(size: (f32, f32), settings: &Settings, point: (f32, f32)) -> bool {
    const REVEAL: f32 = 6.0;
    let (x, y) = point;
    let at = |edge: Edge| match edge {
        Edge::Left => x < REVEAL,
        Edge::Right => x > size.0 - REVEAL,
        Edge::Top => y < REVEAL,
        Edge::Bottom => y > size.1 - REVEAL,
    };
    let hidden = Hidden::of(settings, true);
    (hidden.bar && at(settings.bar_edge)) || (hidden.sites && at(settings.sites_edge))
}

/// Whether the window buttons sit in a floating island now (the dock shows, floating, not hidden).
pub fn floating_island() -> bool {
    state().is_some_and(|st| !(st.hidden.bar && st.hidden.sites) && caption_floats(&st.settings))
}

/// The height of the fixed bar when it runs along the top of the window.
pub fn top_strip(size: (f32, f32)) -> Option<f32> {
    let st = state().filter(|st| !st.hidden.bar && st.settings.bar_style == BarStyle::Fixed)?;
    let bar = controls(size)?.0.bar;
    (!is_vertical(st.settings.bar_edge) && bar.y <= 0.0).then_some(bar.h)
}

/// Whether the dock is the layout on screen.
pub fn active() -> bool {
    state().is_some()
}

/// The dock's rectangles and controls for a window of `size`, when the dock is shown.
pub fn controls(size: (f32, f32)) -> Option<(Frame, Vec<(Control, Area)>)> {
    let st = state()?;
    let frame = frame_hiding(size, &st.settings, st.sites, st.captions, st.shown, st.hidden);
    let bar_vertical = is_vertical(st.settings.bar_edge);
    let mut out = Vec::new();
    if !st.hidden.bar {
        out.extend(bar_controls(frame.bar, bar_vertical, frame.fused.then_some(st.sites), st.downloads));
    }
    if !frame.fused && !st.hidden.sites {
        out.extend(sites_controls(frame.sites, is_vertical(st.settings.sites_edge), st.sites));
    }
    // The cells move with the scroll; the region stays put.
    let mut cells = Vec::new();
    for (control, area) in &out {
        if *control == Control::Sites {
            let vertical = if frame.fused { bar_vertical } else { is_vertical(st.settings.sites_edge) };
            for (i, cell) in site_cells(*area, vertical, st.sites, st.scroll) {
                cells.push((Control::Site(i), cell.clipped(*area)));
            }
        }
    }
    out.extend(cells);
    Some((frame, out))
}

/// The page cards of a site: a card's height over a horizontal sites strip, and a list row
/// beside a vertical one.
pub const PAGE_CARD_H: f32 = 96.0;
pub const LIST_ROW: f32 = 36.0;
const PANEL_PAD: f32 = 8.0;
const PANEL_GAP: f32 = 8.0;
const CARD_GAP: f32 = 8.0;
const CARD_MIN_W: f32 = 96.0;
const CARD_MAX_W: f32 = 176.0;
const LIST_W: f32 = 240.0;
/// A page's close button.
pub const CLOSE: f32 = 22.0;

/// The width of one page card in a horizontal panel of `count` pages in a room `room_w` wide.
fn page_card_w(room_w: f32, count: f32) -> f32 {
    let avail = room_w - 2.0 * PANEL_GAP - 2.0 * PANEL_PAD;
    ((avail - (count - 1.0) * CARD_GAP) / count).clamp(CARD_MIN_W, CARD_MAX_W)
}

/// The length of a page panel's content along its axis, and the most it can take in the
/// room. Content past the room scrolls.
fn page_extent(room: Area, sites_edge: Edge, count: f32) -> (f32, f32) {
    if is_vertical(sites_edge) {
        (count * LIST_ROW + 2.0 * PANEL_PAD, room.h - 2.0 * PANEL_GAP)
    } else {
        let card_w = page_card_w(room.w, count);
        (count * card_w + (count - 1.0) * CARD_GAP + 2.0 * PANEL_PAD, room.w - 2.0 * PANEL_GAP)
    }
}

/// How far the pages of a panel scroll: nothing while they fit.
pub fn max_page_scroll(room: Area, sites_edge: Edge, count: usize) -> f32 {
    let (content, cap) = page_extent(room, sites_edge, count.max(1) as f32);
    (content - cap).max(0.0)
}

/// The panel of a site's pages and, per page, its card and close button. The panel sits
/// beside the sites strip, away from the window edge the strip is on; `cell` is the site's.
/// The panel stays in the frame's room; pages that do not fit are scrolled by `scroll`
/// (clamped), and the panel takes only the room it can get.
pub fn pages_layout(frame: &Frame, sites_edge: Edge, cell: Area, count: usize, scroll: f32) -> (Area, Vec<(Area, Area)>) {
    let room = frame.room;
    let n = count.max(1) as f32;
    let (content, cap) = page_extent(room, sites_edge, n);
    let len = content.min(cap).max(0.0);
    let scroll = scroll.clamp(0.0, (content - len).max(0.0));
    if is_vertical(sites_edge) {
        let x = if sites_edge == Edge::Left { frame.sites.right() + PANEL_GAP } else { frame.sites.x - PANEL_GAP - LIST_W };
        let y = (cell.y + cell.h / 2.0 - len / 2.0).clamp(room.y + PANEL_GAP, (room.bottom() - PANEL_GAP - len).max(room.y + PANEL_GAP));
        let panel = Area::new(x.max(0.0), y, LIST_W, len);
        let cards = (0..count)
            .map(|i| {
                let top = panel.y + PANEL_PAD + i as f32 * LIST_ROW - scroll;
                let row = Area::new(panel.x + PANEL_PAD, top, LIST_W - 2.0 * PANEL_PAD, LIST_ROW);
                (row, Area::new(row.right() - CLOSE - 4.0, row.y + (LIST_ROW - CLOSE) / 2.0, CLOSE, CLOSE))
            })
            .collect();
        (panel, cards)
    } else {
        let card_w = page_card_w(room.w, n);
        let h = PAGE_CARD_H + 2.0 * PANEL_PAD;
        let y = if sites_edge == Edge::Top { frame.sites.bottom() + PANEL_GAP } else { frame.sites.y - PANEL_GAP - h };
        let y = y.clamp(room.y, (room.bottom() - h).max(room.y));
        let x = (cell.x + cell.w / 2.0 - len / 2.0).clamp(room.x + PANEL_GAP, (room.right() - PANEL_GAP - len).max(room.x + PANEL_GAP));
        let panel = Area::new(x, y, len, h);
        let cards = (0..count)
            .map(|i| {
                let left = panel.x + PANEL_PAD + i as f32 * (card_w + CARD_GAP) - scroll;
                let card = Area::new(left, panel.y + PANEL_PAD, card_w, PAGE_CARD_H);
                (card, Area::new(card.right() - CLOSE - 4.0, card.y + 4.0, CLOSE, CLOSE))
            })
            .collect();
        (panel, cards)
    }
}

/// The scroll that brings page `index` of a panel into view, nearest to `scroll`.
pub fn reveal_page(frame: &Frame, sites_edge: Edge, cell: Area, count: usize, index: usize, scroll: f32) -> f32 {
    let (panel, _) = pages_layout(frame, sites_edge, cell, count, 0.0);
    let vertical = is_vertical(sites_edge);
    let (card, step) = if vertical {
        (LIST_ROW, LIST_ROW)
    } else {
        let w = page_card_w(frame.room.w, count.max(1) as f32);
        (w, w + CARD_GAP)
    };
    let len = if vertical { panel.h } else { panel.w };
    let start = PANEL_PAD + index as f32 * step;
    let end = start + card;
    let mut scroll = scroll;
    if start - PANEL_PAD < scroll {
        scroll = start - PANEL_PAD;
    } else if end + PANEL_PAD > scroll + len {
        scroll = end + PANEL_PAD - len;
    }
    scroll.clamp(0.0, max_page_scroll(frame.room, sites_edge, count))
}

/// The notice's close cross at its right end.
pub fn notice_close(notice: Area) -> Area {
    Area::new(notice.right() - NOTICE_PAD + 4.0 - NOTICE_CLOSE, notice.y + (notice.h - NOTICE_CLOSE) / 2.0, NOTICE_CLOSE, NOTICE_CLOSE)
}

/// The notice's quiet Reload button, left of the close cross. Its width never shrinks.
pub fn notice_reload(notice: Area) -> Area {
    let close = notice_close(notice);
    Area::new(close.x - 4.0 - NOTICE_RELOAD_W, notice.y + (notice.h - NOTICE_BUTTON_H) / 2.0, NOTICE_RELOAD_W, NOTICE_BUTTON_H)
}

/// The notice's warning icon at its start.
pub fn notice_icon(notice: Area) -> Area {
    Area::new(notice.x + NOTICE_PAD, notice.y + (notice.h - NOTICE_ICON) / 2.0, NOTICE_ICON, NOTICE_ICON)
}

/// The notice's one line of text: between the icon and the Reload button.
pub fn notice_text(notice: Area) -> Area {
    let icon = notice_icon(notice);
    let reload = notice_reload(notice);
    let x = icon.right() + 8.0;
    Area::new(x, notice.y, (reload.x - 8.0 - x).max(0.0), notice.h)
}


/// Black or white, whichever reads better on `bg` at 4.5:1 or more (white when neither does).
pub fn ink_for(bg: (u8, u8, u8)) -> (u8, u8, u8) {
    let black = contrast(bg, (0, 0, 0));
    let white = contrast(bg, (255, 255, 255));
    if black >= white { (0, 0, 0) } else { (255, 255, 255) }
}

/// WCAG contrast ratio of two sRGB colours.
pub fn contrast(a: (u8, u8, u8), b: (u8, u8, u8)) -> f32 {
    let lum = |(r, g, b): (u8, u8, u8)| {
        let lin = |c: u8| {
            let c = c as f32 / 255.0;
            if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// Whether the joined bar takes the page's colour: on by default, fused and fixed only.
pub fn blends(st: &State, frame: &Frame) -> bool {
    st.settings.blend && frame.fused && st.settings.bar_style == BarStyle::Fixed
}

/// A host's site: the tabs on it, in the order they were opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteGroup {
    /// The host without `www.`; empty for pages with no host.
    pub host: String,
    pub tabs: Vec<TabId>,
}

/// Groups tabs by host, in the order the hosts first appear.
pub fn group_sites(tabs: &[(TabId, &str)]) -> Vec<SiteGroup> {
    let mut groups: Vec<SiteGroup> = Vec::new();
    for &(id, host) in tabs {
        let host = host.strip_prefix("www.").unwrap_or(host);
        match groups.iter_mut().find(|g| g.host == host) {
            Some(group) => group.tabs.push(id),
            None => groups.push(SiteGroup { host: host.to_string(), tabs: vec![id] }),
        }
    }
    groups
}

/// The controls of a bar strip, in order. `sites` is `Some(count)` when the sites share the
/// strip; `downloads` adds the downloads button before the menu.
pub fn bar_controls(bar: Area, vertical: bool, sites: Option<usize>, downloads: bool) -> Vec<(Control, Area)> {
    if vertical {
        column_controls(bar, sites, downloads)
    } else {
        row_controls(bar, sites, downloads)
    }
}

fn row_controls(bar: Area, sites: Option<usize>, downloads: bool) -> Vec<(Control, Area)> {
    let cy = bar.y + (bar.h - BUTTON) / 2.0;
    let mut out = Vec::new();
    let mut x = bar.x + PAD;
    for control in [Control::Back, Control::Forward, Control::Reload] {
        out.push((control, Area::new(x, cy, BUTTON, BUTTON)));
        x += BUTTON + TIGHT;
    }
    let menu_x = bar.right() - PAD - BUTTON;
    out.push((Control::Menu, Area::new(menu_x, cy, BUTTON, BUTTON)));
    let mut tail = menu_x;
    if downloads {
        tail -= TIGHT + BUTTON;
        out.push((Control::Downloads, Area::new(tail, cy, BUTTON, BUTTON)));
    }
    match sites {
        None => {
            let x = x + GAP;
            let address = Area::new(x, bar.y + (bar.h - BUTTON) / 2.0, (tail - GAP - x).max(0.0), BUTTON);
            out.push((Control::Address, address));
        }
        Some(count) => {
            let start = x + GAP;
            let room = tail - start - CELL - address_min(bar.w) - 2.0 * GAP;
            // Whole cells only: a cell that does not fit is left out, not cut.
            let region_w = whole_cells((count as f32 * CELL).min(room.max(0.0)));
            let cell_y = bar.y + (bar.h - CELL) / 2.0;
            out.push((Control::Sites, Area::new(start, cell_y, region_w, CELL)));
            let plus_x = start + region_w;
            out.push((Control::Plus, Area::new(plus_x, cell_y, CELL, CELL)));
            let address_x = plus_x + CELL + GAP;
            let address_w = (tail - GAP - address_x).max(0.0);
            out.push((Control::Address, Area::new(address_x, bar.y + (bar.h - BUTTON) / 2.0, address_w, BUTTON)));
        }
    }
    out
}

fn column_controls(bar: Area, sites: Option<usize>, downloads: bool) -> Vec<(Control, Area)> {
    let cx = bar.x + (bar.w - BUTTON) / 2.0;
    let cell_x = bar.x + (bar.w - CELL) / 2.0;
    let mut out = Vec::new();
    let mut y = bar.y + PAD;
    let menu_y = bar.bottom() - PAD - BUTTON;
    let mut tail = menu_y;
    out.push((Control::Menu, Area::new(cx, menu_y, BUTTON, BUTTON)));
    if downloads {
        tail -= TIGHT + BUTTON;
        out.push((Control::Downloads, Area::new(cx, tail, BUTTON, BUTTON)));
    }
    tail -= GAP;
    match sites {
        None => {
            for control in [Control::Back, Control::Forward, Control::Reload] {
                out.push((control, Area::new(cx, y, BUTTON, BUTTON)));
                y += BUTTON + TIGHT;
            }
            out.push((Control::Address, Area::new(cx, y + GAP, BUTTON, BUTTON)));
        }
        Some(count) => {
            for control in [Control::Back, Control::Forward, Control::Reload] {
                out.push((control, Area::new(cx, y, BUTTON, BUTTON)));
                y += BUTTON + TIGHT;
            }
            let start = y + GAP;
            // The plus and the search button stay below the cells.
            let room = tail - start - CELL - BUTTON - GAP;
            let region_h = whole_cells((count as f32 * CELL).min(room.max(0.0)));
            out.push((Control::Sites, Area::new(cell_x, start, CELL, region_h)));
            let plus_y = start + region_h;
            out.push((Control::Plus, Area::new(cell_x, plus_y, CELL, CELL)));
            out.push((Control::Address, Area::new(cx, plus_y + CELL + GAP, BUTTON, BUTTON)));
        }
    }
    out
}

/// `len` cut down to whole cells, so the last cell is never drawn short.
fn whole_cells(len: f32) -> f32 {
    (len / CELL).floor() * CELL
}

/// The controls of a strip that holds only the sites: the cells and the plus.
pub fn sites_controls(strip: Area, vertical: bool, count: usize) -> Vec<(Control, Area)> {
    if vertical {
        // A wide list's rows fill the strip; a rail's cells are square.
        let cell_w = if strip.w > RAIL_THICK + 1.0 { strip.w - 2.0 * PAD } else { CELL };
        let cell_x = strip.x + (strip.w - cell_w) / 2.0;
        let room = strip.h - 2.0 * PAD - CELL;
        let region_h = whole_cells((count as f32 * CELL).min(room.max(0.0)));
        let region = Area::new(cell_x, strip.y + PAD, cell_w, region_h);
        let plus = Area::new(cell_x, region.bottom(), cell_w, CELL);
        vec![(Control::Sites, region), (Control::Plus, plus)]
    } else {
        let cell_y = strip.y + (strip.h - CELL) / 2.0;
        let room = strip.w - 2.0 * PAD - CELL;
        let region_w = whole_cells((count as f32 * CELL).min(room.max(0.0)));
        let region = Area::new(strip.x + PAD, cell_y, region_w, CELL);
        let plus = Area::new(region.right(), cell_y, CELL, CELL);
        vec![(Control::Sites, region), (Control::Plus, plus)]
    }
}

/// The cells of a sites region, with the first cell `scroll` pixels before the region's
/// start. Cells are CELL long (square but in a wide list) and run along the region's long axis.
pub fn site_cells(region: Area, vertical: bool, count: usize, scroll: f32) -> Vec<(usize, Area)> {
    (0..count)
        .map(|i| {
            let offset = i as f32 * CELL - scroll;
            let cell = if vertical {
                Area::new(region.x, region.y + offset, region.w, CELL)
            } else {
                Area::new(region.x + offset, region.y, CELL, CELL)
            };
            (i, cell)
        })
        // Only cells that fit the region whole are shown.
        .filter(|(_, cell)| {
            if vertical {
                cell.y >= region.y - 0.01 && cell.bottom() <= region.bottom() + 0.01
            } else {
                cell.x >= region.x - 0.01 && cell.right() <= region.right() + 0.01
            }
        })
        .collect()
}

/// The largest scroll that keeps the last cell at the region's end.
pub fn max_site_scroll(region: Area, vertical: bool, count: usize) -> f32 {
    let along = if vertical { region.h } else { region.w };
    (count as f32 * CELL - along).max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_reads_at_four_and_a_half_to_one_or_better() {
        for bg in [(255, 255, 255), (0, 0, 0), (244, 234, 217), (27, 36, 48), (194, 65, 12), (251, 139, 75)] {
            let ink = ink_for(bg);
            assert!(contrast(bg, ink) >= 4.5, "{bg:?}");
        }
        assert_eq!(ink_for((255, 255, 255)), (0, 0, 0));
        assert_eq!(ink_for((20, 20, 24)), (255, 255, 255));
    }

    const EDGES: [Edge; 4] = [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom];
    /// The window buttons' width on Windows.
    const CAPTIONS: f32 = 138.0;

    fn overlaps(a: Area, b: Area) -> bool {
        a.w > 0.0 && a.h > 0.0 && b.w > 0.0 && b.h > 0.0 && a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    fn inside(a: Area, window: (f32, f32)) -> bool {
        a.x >= -0.01 && a.y >= -0.01 && a.right() <= window.0 + 0.01 && a.bottom() <= window.1 + 0.01
    }

    fn grow(a: Area, by: f32) -> Area {
        Area::new(a.x - by, a.y - by, a.w + 2.0 * by, a.h + 2.0 * by)
    }

    fn settings(sites: Edge, bar: Edge, style: BarStyle, place: Place) -> Settings {
        Settings { sites_edge: sites, bar_edge: bar, bar_style: style, sites_style: style, bar_place: place, ..Settings::default() }
    }

    /// Checks one configuration: parts inside the window, page clear of the parts when fixed,
    /// controls inside their strip, and no two controls or cells overlapping.
    fn check(size: (f32, f32), s: &Settings, sites: usize, downloads: bool, captions: f32) {
        let f = frame(size, s, sites, captions);
        let vertical_bar = is_vertical(s.bar_edge);
        let vertical_sites = is_vertical(s.sites_edge);
        let mut parts = vec![f.bar];
        if !f.fused {
            parts.push(f.sites);
        }
        for part in &parts {
            assert!(inside(*part, size), "part {part:?} leaves {size:?} for {s:?}");
        }
        assert!(inside(f.page, size), "page leaves {size:?} for {s:?}");
        for (part, style) in [(f.bar, s.bar_style), (f.sites, s.sites_style)] {
            assert!(style == BarStyle::Floating || !overlaps(f.page, part), "page under {part:?} at {size:?} for {s:?}");
        }
        if !f.fused {
            assert!(!overlaps(f.sites, f.bar), "parts overlap at {size:?} for {s:?}");
        }
        // Islands never touch, not even in a corner.
        if s.bar_style == BarStyle::Floating && s.sites_style == BarStyle::Floating {
            let mut islands = parts.clone();
            if captions > 0.0 {
                islands.push(f.caption);
            }
            for i in 0..islands.len() {
                for j in i + 1..islands.len() {
                    assert!(!overlaps(grow(islands[i], 1.0), islands[j]), "islands touch at {size:?} for {s:?}");
                }
            }
        }
        // The window buttons keep their own island or band, clear of the parts.
        if captions > 0.0 {
            assert!(inside(f.caption, size), "caption leaves {size:?} for {s:?}");
            for part in &parts {
                assert!(!overlaps(f.caption, *part), "caption {:?} under {part:?} at {size:?} for {s:?}", f.caption);
            }
        }

        // (control, strip it sits in) for every control of the dock.
        let groups: Vec<(Vec<(Control, Area)>, Area, bool)> = if f.fused {
            vec![(bar_controls(f.bar, vertical_bar, Some(sites), downloads), f.bar, vertical_bar)]
        } else {
            vec![
                (bar_controls(f.bar, vertical_bar, None, downloads), f.bar, vertical_bar),
                (sites_controls(f.sites, vertical_sites, sites), f.sites, vertical_sites),
            ]
        };
        let mut controls: Vec<Area> = Vec::new();
        let mut cells: Vec<Area> = Vec::new();
        let mut regions: Vec<Area> = Vec::new();
        for (list, strip, vertical) in groups {
            for (control, area) in list {
                assert!(inside(area, size), "{control:?} {area:?} outside {size:?} for {s:?}");
                assert!(inside(area, (strip.right(), strip.bottom())), "{control:?} {area:?} outside its strip {strip:?}");
                if control == Control::Sites {
                    regions.push(area);
                    for (_, cell) in site_cells(area, vertical, sites, 0.0) {
                        cells.push(cell.clipped(area));
                    }
                } else {
                    controls.push(area);
                }
            }
        }
        for i in 0..controls.len() {
            for j in i + 1..controls.len() {
                assert!(!overlaps(controls[i], controls[j]), "{:?} and {:?} overlap at {size:?} for {s:?}", controls[i], controls[j]);
            }
        }
        for i in 0..cells.len() {
            for j in i + 1..cells.len() {
                assert!(!overlaps(cells[i], cells[j]), "cells overlap at {size:?} for {s:?}");
            }
            for other in &controls {
                assert!(!overlaps(cells[i], *other), "cell {:?} under {other:?} at {size:?} for {s:?}", cells[i]);
            }
        }
        let _ = regions;
    }

    #[test]
    fn no_part_overlaps_at_any_width_for_all_sixteen_edge_pairs() {
        for &sites_edge in &EDGES {
            for &bar_edge in &EDGES {
                for style in [BarStyle::Fixed, BarStyle::Floating] {
                    for place in [Place::Start, Place::Middle, Place::End] {
                        let s = settings(sites_edge, bar_edge, style, place);
                        for width in (480..=2560).step_by(8) {
                            for height in [360.0, 800.0] {
                                for sites in [0, 4, 9] {
                                    for downloads in [false, true] {
                                        check((width as f32, height), &s, sites, downloads, 0.0);
                                        check((width as f32, height), &s, sites, downloads, CAPTIONS);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn parts_with_their_own_styles_never_overlap() {
        for &sites_edge in &EDGES {
            for &bar_edge in &EDGES {
                for (sites_style, bar_style) in [(BarStyle::Fixed, BarStyle::Fixed), (BarStyle::Fixed, BarStyle::Floating), (BarStyle::Floating, BarStyle::Fixed), (BarStyle::Floating, BarStyle::Floating)] {
                    for place in [Place::Start, Place::Middle, Place::End] {
                        for names in [false, true] {
                            let s = Settings { sites_style, sites_place: place, sites_names: names, ..settings(sites_edge, bar_edge, bar_style, place) };
                            for width in (640..=1920).step_by(64) {
                                for sites in [0, 4, 30] {
                                    check((width as f32, 700.0), &s, sites, true, 0.0);
                                    check((width as f32, 700.0), &s, sites, true, CAPTIONS);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_hidden_part_gives_its_room_and_the_other_stays() {
        let s = Settings { hide_on_scroll: true, ..settings(Edge::Left, Edge::Bottom, BarStyle::Fixed, Place::Middle) };
        let hidden = Hidden::of(&s, true);
        assert_eq!(hidden, Hidden { sites: false, bar: true });
        let f = frame_hiding((800.0, 600.0), &s, 3, 0.0, Shown::default(), hidden);
        assert_eq!(f.page, Area::new(RAIL_THICK, 0.0, 800.0 - RAIL_THICK, 600.0));
        assert!(!near_edge((800.0, 600.0), &s, (2.0, 300.0)));
    }

    #[test]
    fn fused_bar_takes_one_strip_and_separate_bars_take_two() {
        let fused = frame((1280.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Fixed, Place::Middle), 5, 0.0);
        assert!(fused.fused);
        assert_eq!(fused.sites, fused.bar);
        assert_eq!(fused.bar.h, BAR_THICK);
        let split = frame((1280.0, 800.0), &settings(Edge::Left, Edge::Bottom, BarStyle::Fixed, Place::Middle), 5, 0.0);
        assert!(!split.fused);
        assert_eq!(split.sites, Area::new(0.0, 0.0, RAIL_THICK, 800.0));
        assert_eq!(split.bar, Area::new(RAIL_THICK, 800.0 - BAR_THICK, 1280.0 - RAIL_THICK, BAR_THICK));
        assert_eq!(split.page, Area::new(RAIL_THICK, 0.0, 1280.0 - RAIL_THICK, 800.0 - BAR_THICK));
    }

    #[test]
    fn fixed_page_gets_the_rest_and_floating_page_gets_all() {
        let fixed = frame((1000.0, 600.0), &settings(Edge::Top, Edge::Top, BarStyle::Fixed, Place::Middle), 3, 0.0);
        assert_eq!(fixed.page, Area::new(0.0, BAR_THICK, 1000.0, 600.0 - BAR_THICK));
        let floating = frame((1000.0, 600.0), &settings(Edge::Top, Edge::Top, BarStyle::Floating, Place::Middle), 3, 0.0);
        assert_eq!(floating.page, Area::new(0.0, 0.0, 1000.0, 600.0));
        assert_eq!(floating.bar.y, BAR_MARGIN);
    }

    #[test]
    fn floating_bar_is_capped_and_placed_along_its_edge() {
        let start = frame((2560.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Floating, Place::Start), 3, 0.0);
        assert_eq!(start.bar.w, FLOAT_MAX);
        assert_eq!(start.bar.x, BAR_MARGIN);
        let end = frame((2560.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Floating, Place::End), 3, 0.0);
        assert_eq!(end.bar.right(), 2560.0 - BAR_MARGIN);
        let middle = frame((2560.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Floating, Place::Middle), 3, 0.0);
        assert!((middle.bar.x - (2560.0 - FLOAT_MAX) / 2.0).abs() < 0.01);
    }

    #[test]
    fn site_regions_hold_whole_cells_only() {
        for width in (480..=2560).step_by(8) {
            for count in [1, 4, 9] {
                let bar = Area::new(0.0, 0.0, width as f32, BAR_THICK);
                let fused = bar_controls(bar, false, Some(count), false);
                let region = fused.iter().find(|(c, _)| *c == Control::Sites).expect("sites").1;
                let cells = region.w / CELL;
                assert!((cells - cells.round()).abs() < 1e-3, "region {region:?} at {width}");
                let split = sites_controls(Area::new(0.0, 0.0, width as f32, BAR_THICK), false, count);
                let region = split[0].1;
                let cells = region.w / CELL;
                assert!((cells - cells.round()).abs() < 1e-3, "split region {region:?} at {width}");
            }
        }
    }

    #[test]
    fn fused_address_keeps_its_minimum_at_every_width() {
        for width in (480..=2560).step_by(8) {
            for sites in [0, 4, 9] {
                for downloads in [false, true] {
                    let bar = Area::new(0.0, 0.0, width as f32, BAR_THICK);
                    let controls = bar_controls(bar, false, Some(sites), downloads);
                    let address = controls.iter().find(|(c, _)| *c == Control::Address).expect("address").1;
                    assert!(address.w + 0.01 >= address_min(bar.w), "address {address:?} at {width} with {sites} sites");
                }
            }
        }
    }

    #[test]
    fn address_shrinks_before_the_sites_scroll() {
        let bar = Area::new(0.0, 0.0, 480.0, BAR_THICK);
        let few = bar_controls(bar, false, Some(2), false);
        let address = few.iter().find(|(c, _)| *c == Control::Address).expect("address").1;
        assert!(address.w >= address_min(480.0) - 0.01);
        let many = bar_controls(bar, false, Some(9), false);
        let region = many.iter().find(|(c, _)| *c == Control::Sites).expect("sites").1;
        let address = many.iter().find(|(c, _)| *c == Control::Address).expect("address").1;
        assert!(region.w < 9.0 * CELL);
        assert!(address.w >= address_min(480.0) - 0.01);
    }

    #[test]
    fn tabs_group_by_host_in_first_seen_order() {
        let a = TabId::new(1);
        let b = TabId::new(2);
        let c = TabId::new(3);
        let groups = group_sites(&[(a, "www.rust-lang.org"), (b, "github.com"), (c, "rust-lang.org")]);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0], SiteGroup { host: "rust-lang.org".into(), tabs: vec![a, c] });
        assert_eq!(groups[1].host, "github.com");
    }

    #[test]
    fn floating_islands_share_a_12_px_margin_and_their_tops_line_up() {
        let s = settings(Edge::Left, Edge::Top, BarStyle::Floating, Place::Start);
        let f = frame((1280.0, 820.0), &s, 3, 138.0);
        assert_eq!(BAR_MARGIN, SITES_MARGIN);
        assert_eq!(f.sites.y, SITES_MARGIN);
        assert_eq!(f.bar.y, BAR_MARGIN);
        assert!(f.bar.x >= f.sites.right() + FLOAT_GAP - 0.01, "the bar clears the sites island");
    }

    #[test]
    fn a_capped_sites_island_ends_just_after_its_plus() {
        let s = settings(Edge::Left, Edge::Bottom, BarStyle::Floating, Place::Middle);
        for height in (300..=900).step_by(7) {
            let f = frame((1280.0, height as f32), &s, 30, 0.0);
            let controls = sites_controls(f.sites, true, 30);
            let plus = controls.iter().find(|(c, _)| *c == Control::Plus).map(|(_, a)| *a).expect("the plus");
            let region = controls.iter().find(|(c, _)| *c == Control::Sites).map(|(_, a)| *a).expect("the sites");
            assert!((f.sites.bottom() - plus.bottom() - PAD).abs() < 0.01, "gap under the plus at height {height}");
            assert!((region.y - f.sites.y - PAD).abs() < 0.01, "gap above the first cell at height {height}");
        }
    }

    #[test]
    fn pages_that_do_not_fit_scroll_inside_a_fixed_panel() {
        for &edge in &EDGES {
            let s = settings(edge, edge, BarStyle::Fixed, Place::Middle);
            let vertical = is_vertical(edge);
            for width in [480.0, 800.0, 1280.0] {
                let size = (width, if vertical { 300.0 } else { 600.0 });
                let f = frame(size, &s, 3, 0.0);
                let cell = Area::new(f.sites.x + 8.0, f.sites.y + 4.0, CELL, CELL);
                let count = 24;
                let max = max_page_scroll(f.room, edge, count);
                assert!(max > 0.0, "{count} pages should overflow {size:?} for {edge:?}");
                let (panel0, cards0) = pages_layout(&f, edge, cell, count, 0.0);
                let (panel, cards) = pages_layout(&f, edge, cell, count, max);
                assert!(inside(panel, size), "panel {panel:?} leaves {size:?} for {edge:?}");
                assert!(panel0.x == panel.x && panel0.y == panel.y && panel0.w == panel.w && panel0.h == panel.h, "the panel moved while scrolling");
                // Cards keep their size: scrolling never narrows them.
                assert_eq!(cards0[0].0.w, cards[0].0.w);
                assert_eq!(cards0[0].0.h, cards[0].0.h);
                // Scrolled to the end, the last card sits at the far inner edge; the first is clipped away.
                let (last, _) = cards[count - 1];
                let (end, inner) = if vertical { (last.bottom(), panel.bottom()) } else { (last.right(), panel.right()) };
                assert!((end - (inner - PANEL_PAD)).abs() < 0.01, "last card ends at {end}, panel inner edge {inner} for {edge:?} at {size:?}");
                // Reveal brings any page into view.
                assert_eq!(reveal_page(&f, edge, cell, count, 0, max), 0.0);
                assert!((reveal_page(&f, edge, cell, count, count - 1, 0.0) - max).abs() < 0.01);
                // A short list needs no scroll at all.
                assert_eq!(max_page_scroll(frame(size, &s, 3, 0.0).room, edge, 2), 0.0);
            }
        }
    }

    #[test]
    fn page_panels_stay_clear_of_the_strip_and_inside_the_window() {
        for &edge in &EDGES {
            for style in [BarStyle::Fixed, BarStyle::Floating] {
                let s = settings(edge, edge, style, Place::Middle);
                for width in (480..=2560).step_by(8) {
                    let size = (width as f32, 600.0);
                    let f = frame(size, &s, 3, 0.0);
                    let cell = Area::new(f.sites.x + 8.0, f.sites.y + 4.0, CELL, CELL);
                    for count in 2..=4 {
                        let (panel, cards) = pages_layout(&f, edge, cell, count, 0.0);
                        assert!(inside(panel, size), "panel {panel:?} leaves {size:?} for {edge:?}");
                        assert!(!overlaps(panel, f.sites), "panel covers the strip at {size:?} for {edge:?}");
                        assert_eq!(cards.len(), count);
                        for (card, close) in cards {
                            assert!(inside(card, size) && inside(close, size));
                            assert!(card.x >= panel.x - 0.01 && card.right() <= panel.right() + 0.01);
                            assert!(!overlaps(close, card) || close.x >= card.x);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_hidden_dock_leaves_the_page_the_whole_window() {
        let s = settings(Edge::Bottom, Edge::Bottom, BarStyle::Fixed, Place::Middle);
        let st = State { settings: s, sites: 3, downloads: false, scroll: 0.0, captions: 0.0, hidden: Hidden { sites: true, bar: true }, page_scroll: 0.0, shown: Shown::default() };
        set_state(Some(st));
        let (frame, controls) = controls((800.0, 600.0)).expect("the dock is on");
        set_state(None);
        assert!(controls.is_empty());
        assert_eq!(frame.page, Area::new(0.0, 0.0, 800.0, 600.0));
        let s = Settings { hide_on_scroll: true, ..s };
        assert!(near_edge((800.0, 600.0), &s, (400.0, 597.0)));
        assert!(!near_edge((800.0, 600.0), &s, (400.0, 300.0)));
    }

    #[test]
    fn site_cells_scroll_and_clip_to_the_region() {
        let region = Area::new(0.0, 5.0, 3.0 * CELL, CELL);
        assert_eq!(site_cells(region, false, 3, 0.0).len(), 3);
        let scrolled = site_cells(region, false, 6, 10.0);
        // The cell cut by the scroll is left out, not drawn half.
        assert_eq!(scrolled.first().map(|(i, _)| *i), Some(1));
        assert!(scrolled.iter().all(|(_, c)| region.clipped(*c) == *c));
        assert_eq!(max_site_scroll(region, false, 6), 3.0 * CELL);
        assert_eq!(max_site_scroll(region, false, 2), 0.0);
    }

    /// The chrome a configuration shows, named: the dock, the cards, the find bar and an open
    /// site's panel. The page is included only when fixed, where it is not under the islands.
    fn chrome_of(size: (f32, f32), s: &Settings, sites: usize, captions: f32, shown: Shown, pages: usize, find: bool) -> (Frame, Vec<(&'static str, Area)>) {
        let panel_of = |f: &Frame| (pages >= 2).then(|| {
            let cell = Area::new(f.sites.x + PAD, f.sites.y + PAD, CELL, CELL);
            pages_layout(f, s.sites_edge, cell, pages, 0.0).0
        });
        let with_panel = Shown { panel: pages >= 2, ..shown };
        let mut f = frame_shown(size, s, sites, captions, with_panel);
        let mut panel = panel_of(&f);
        // A find bar that cannot clear an open panel closes the panel, as the window does.
        if let (true, Some(p)) = (find, panel) {
            let bar = crate::ui::view::find_area(f.room, Some(p));
            if bar.x < p.right() && p.x < bar.right() && bar.y < p.bottom() && p.y < bar.bottom() {
                f = frame_shown(size, s, sites, captions, Shown { panel: false, ..shown });
                panel = None;
            }
        }
        let mut out = Vec::new();
        if !f.fused {
            out.push(("sites", f.sites));
        }
        out.push(("bar", f.bar));
        if captions > 0.0 {
            out.push(("caption", f.caption));
        }
        if let Some(n) = f.notice {
            out.push(("notice", n));
        }
        if let Some(c) = f.console {
            out.push(("console", c));
        }
        if find {
            out.push(("find", crate::ui::view::find_area(f.room, panel)));
        }
        if let Some(p) = panel {
            out.push(("panel", p));
        }
        (f, out)
    }

    #[test]
    fn cards_and_panels_never_overlap_the_dock_or_each_other() {
        let sizes = [(500.0, 400.0), (900.0, 600.0), (1280.0, 800.0), (1920.0, 1080.0)];
        let shown_cases = [
            Shown { panel: false, notice: false, console: None },
            Shown { panel: false, notice: true, console: None },
            Shown { panel: false, notice: false, console: Some((ToolsSide::Bottom, 320)) },
            Shown { panel: false, notice: true, console: Some((ToolsSide::Bottom, 90)) },
            Shown { panel: false, notice: true, console: Some((ToolsSide::Left, 460)) },
            Shown { panel: false, notice: false, console: Some((ToolsSide::Right, 3000)) },
        ];
        for size in sizes {
            for &sites_edge in &EDGES {
                for &bar_edge in &EDGES {
                    for style in [BarStyle::Fixed, BarStyle::Floating] {
                        for place in [Place::Start, Place::Middle, Place::End] {
                            let s = settings(sites_edge, bar_edge, style, place);
                            for sites in [0, 3, 12] {
                                for captions in [0.0, CAPTIONS] {
                                    for shown in shown_cases {
                                        for pages in [0, 3] {
                                            for find in [false, true] {
                                                let (f, chrome) = chrome_of(size, &s, sites, captions, shown, pages, find);
                                                let ctx = format!("{size:?} {s:?} sites {sites} captions {captions} {shown:?} pages {pages} find {find}");
                                                for (name, area) in &chrome {
                                                    assert!(inside(*area, size), "{name} {area:?} leaves the window: {ctx}");
                                                }
                                                let beside = shown.console.is_some_and(|(side, _)| side != ToolsSide::Bottom);
                                                for i in 0..chrome.len() {
                                                    for j in i + 1..chrome.len() {
                                                        // A site's panel opens over tools at the side.
                                                        if beside && chrome[i].0 == "console" && chrome[j].0 == "panel" {
                                                            continue;
                                                        }
                                                        assert!(!overlaps(chrome[i].1, chrome[j].1), "{} {:?} and {} {:?} overlap: {ctx}", chrome[i].0, chrome[i].1, chrome[j].0, chrome[j].1);
                                                    }
                                                }
                                                assert!(f.ground.union(f.page) == f.ground, "the page leaves its ground: {ctx}");
                                                if style == BarStyle::Floating {
                                                    assert_eq!(f.ground, Area::new(0.0, 0.0, size.0, size.1), "a bare strip beside the page: {ctx}");
                                                }
                                                if style == BarStyle::Fixed {
                                                    // The page keeps clear of every strip and card, but not of the window buttons' band.
                                                    for (name, area) in chrome.iter().filter(|(n, _)| matches!(*n, "sites" | "bar" | "console")) {
                                                        assert!(!overlaps(f.page, *area), "page under {name} {area:?}: {ctx}");
                                                    }
                                                }
                                                // Every button of a card or panel is hit at its centre, and nothing else is there.
                                                let mut buttons = Vec::new();
                                                if let Some(n) = f.notice {
                                                    buttons.push(("reload", notice_reload(n), n));
                                                    buttons.push(("close", notice_close(n), n));
                                                }
                                                for (name, button, card) in buttons {
                                                    assert!(card.contains((button.x + button.w / 2.0, button.y + button.h / 2.0)), "{name} outside its card: {ctx}");
                                                    let centre = (button.x + button.w / 2.0, button.y + button.h / 2.0);
                                                    for (other, area) in &chrome {
                                                        if *area != card {
                                                            assert!(!area.contains(centre), "{name} under {other}: {ctx}");
                                                        }
                                                    }
                                                }
                                                if chrome.iter().any(|(n, _)| *n == "panel") {
                                                    let cell = Area::new(f.sites.x + PAD, f.sites.y + PAD, CELL, CELL);
                                                    let (panel, cards) = pages_layout(&f, s.sites_edge, cell, pages, 0.0);
                                                    for (_, close) in cards {
                                                        let centre = (close.x + close.w / 2.0, close.y + close.h / 2.0);
                                                        // A close button scrolled out of the panel is not pointed at.
                                                        if !panel.contains(centre) {
                                                            continue;
                                                        }
                                                        for (other, area) in chrome.iter().filter(|(n, _)| *n != "panel" && !(beside && *n == "console")) {
                                                            assert!(!area.contains(centre), "page close under {other}: {ctx}");
                                                        }
                                                    }
                                                }
                                                // The room left for panels never reaches a card.
                                                for (name, area) in chrome.iter().filter(|(n, _)| matches!(*n, "notice" | "console" | "bar" | "sites")) {
                                                    let room = f.room;
                                                    if room.w > 0.0 && room.h > 0.0 {
                                                        assert!(!overlaps(room, *area), "room under {name}: {ctx}");
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
