//! Geometry of the dock: the site icons and the address bar on the window edges.
//! Pure functions only; drawing and input read these rectangles.

use super::draw::Area;
use crate::storage::settings::{BarStyle, Edge, Place, Settings};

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
/// The room the address keeps before the sites scroll.
pub const ADDRESS_MIN: f32 = 120.0;
/// A floating part's margin from the window edge.
pub const FLOAT_MARGIN: f32 = 16.0;
/// Gap between two floating parts on different edges.
const FLOAT_GAP: f32 = 8.0;
/// The longest a floating part gets along its edge.
pub const FLOAT_MAX: f32 = 980.0;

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
    /// Whether both parts share one strip on the same edge.
    pub fused: bool,
}

pub const fn is_vertical(edge: Edge) -> bool {
    matches!(edge, Edge::Left | Edge::Right)
}

const fn thickness(edge: Edge) -> f32 {
    if is_vertical(edge) { RAIL_THICK } else { BAR_THICK }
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

/// A floating strip at `edge` inside `rest`: its length is the natural one capped by
/// the room and `FLOAT_MAX`, and it sits at the start, middle or end of the edge.
fn float(rest: &mut Area, edge: Edge, natural: f32, place: Place) -> Area {
    let thick = thickness(edge);
    let along = if is_vertical(edge) { rest.h } else { rest.w };
    let len = natural.min(FLOAT_MAX).min(along).max(0.0);
    let offset = match place {
        Place::Start => 0.0,
        Place::Middle => (along - len) / 2.0,
        Place::End => along - len,
    };
    let strip = match edge {
        Edge::Left => Area::new(rest.x, rest.y + offset, thick, len),
        Edge::Right => Area::new(rest.right() - thick, rest.y + offset, thick, len),
        Edge::Top => Area::new(rest.x + offset, rest.y, len, thick),
        Edge::Bottom => Area::new(rest.x + offset, rest.bottom() - thick, len, thick),
    };
    take(rest, edge, thick, FLOAT_GAP);
    strip
}

/// The natural length of a strip of `count` site cells, with the plus cell and padding.
fn sites_natural(count: usize) -> f32 {
    (count + 1) as f32 * CELL + 2.0 * PAD
}

/// The rectangles of the dock for a window of `size`, with `sites` site icons.
pub fn frame(size: (f32, f32), settings: &Settings, sites: usize) -> Frame {
    let window = Area::new(0.0, 0.0, size.0, size.1);
    let fused = settings.sites_edge == settings.bar_edge;
    let place = settings.bar_place;
    // Vertical edges are cut first, so a horizontal strip never runs under a column.
    let mut order = [(settings.sites_edge, true), (settings.bar_edge, false)];
    if !is_vertical(settings.sites_edge) && is_vertical(settings.bar_edge) {
        order.swap(0, 1);
    }
    let mut rest = window;
    let mut sites_strip = None;
    let mut bar_strip = None;
    match settings.bar_style {
        BarStyle::Fixed => {
            if fused {
                let strip = take(&mut rest, settings.bar_edge, thickness(settings.bar_edge), 0.0);
                return Frame { sites: strip, bar: strip, page: rest, fused };
            }
            for (edge, is_sites) in order {
                let strip = take(&mut rest, edge, thickness(edge), 0.0);
                if is_sites {
                    sites_strip = Some(strip);
                } else {
                    bar_strip = Some(strip);
                }
            }
            Frame {
                sites: sites_strip.unwrap_or(window),
                bar: bar_strip.unwrap_or(window),
                page: rest,
                fused,
            }
        }
        BarStyle::Floating => {
            let mut inset = Area::new(
                FLOAT_MARGIN,
                FLOAT_MARGIN,
                (size.0 - 2.0 * FLOAT_MARGIN).max(0.0),
                (size.1 - 2.0 * FLOAT_MARGIN).max(0.0),
            );
            if fused {
                let strip = float(&mut inset, settings.bar_edge, FLOAT_MAX, place);
                return Frame { sites: strip, bar: strip, page: window, fused };
            }
            for (edge, is_sites) in order {
                let natural = if is_sites { sites_natural(sites) } else { FLOAT_MAX };
                let strip = float(&mut inset, edge, natural, place);
                if is_sites {
                    sites_strip = Some(strip);
                } else {
                    bar_strip = Some(strip);
                }
            }
            Frame {
                sites: sites_strip.unwrap_or(window),
                bar: bar_strip.unwrap_or(window),
                page: window,
                fused,
            }
        }
    }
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
            let room = tail - start - CELL - ADDRESS_MIN - 2.0 * GAP;
            let region_w = (count as f32 * CELL).min(room.max(0.0));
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
            let region_h = (count as f32 * CELL).min(room.max(0.0));
            out.push((Control::Sites, Area::new(cell_x, start, CELL, region_h)));
            let plus_y = start + region_h;
            out.push((Control::Plus, Area::new(cell_x, plus_y, CELL, CELL)));
            out.push((Control::Address, Area::new(cx, plus_y + CELL + GAP, BUTTON, BUTTON)));
        }
    }
    out
}

/// The controls of a strip that holds only the sites: the cells and the plus.
pub fn sites_controls(strip: Area, vertical: bool, count: usize) -> Vec<(Control, Area)> {
    if vertical {
        let cell_x = strip.x + (strip.w - CELL) / 2.0;
        let room = strip.h - 2.0 * PAD - CELL;
        let region_h = (count as f32 * CELL).min(room.max(0.0));
        let region = Area::new(cell_x, strip.y + PAD, CELL, region_h);
        let plus = Area::new(cell_x, region.bottom(), CELL, CELL);
        vec![(Control::Sites, region), (Control::Plus, plus)]
    } else {
        let cell_y = strip.y + (strip.h - CELL) / 2.0;
        let room = strip.w - 2.0 * PAD - CELL;
        let region_w = (count as f32 * CELL).min(room.max(0.0));
        let region = Area::new(strip.x + PAD, cell_y, region_w, CELL);
        let plus = Area::new(region.right(), cell_y, CELL, CELL);
        vec![(Control::Sites, region), (Control::Plus, plus)]
    }
}

/// The cells of a sites region, with the first cell `scroll` pixels before the region's
/// start. Cells are CELL square and run along the region's long axis.
pub fn site_cells(region: Area, vertical: bool, count: usize, scroll: f32) -> Vec<(usize, Area)> {
    (0..count)
        .map(|i| {
            let offset = i as f32 * CELL - scroll;
            let cell = if vertical {
                Area::new(region.x, region.y + offset, CELL, CELL)
            } else {
                Area::new(region.x + offset, region.y, CELL, CELL)
            };
            (i, cell)
        })
        .filter(|(_, cell)| cell.clipped(region).w > 0.0 && cell.clipped(region).h > 0.0)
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

    const EDGES: [Edge; 4] = [Edge::Left, Edge::Top, Edge::Right, Edge::Bottom];

    fn overlaps(a: Area, b: Area) -> bool {
        a.w > 0.0 && a.h > 0.0 && b.w > 0.0 && b.h > 0.0 && a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
    }

    fn inside(a: Area, window: (f32, f32)) -> bool {
        a.x >= -0.01 && a.y >= -0.01 && a.right() <= window.0 + 0.01 && a.bottom() <= window.1 + 0.01
    }

    fn settings(sites: Edge, bar: Edge, style: BarStyle, place: Place) -> Settings {
        Settings { sites_edge: sites, bar_edge: bar, bar_style: style, bar_place: place, ..Settings::default() }
    }

    /// Checks one configuration: parts inside the window, page clear of the parts when fixed,
    /// controls inside their strip, and no two controls or cells overlapping.
    fn check(size: (f32, f32), s: &Settings, sites: usize, downloads: bool) {
        let f = frame(size, s, sites);
        let vertical_bar = is_vertical(s.bar_edge);
        let vertical_sites = is_vertical(s.sites_edge);
        let mut parts = vec![f.bar];
        if !f.fused {
            parts.push(f.sites);
        }
        for part in &parts {
            assert!(inside(*part, size), "part {part:?} leaves {size:?} for {s:?}");
        }
        if s.bar_style == BarStyle::Fixed {
            assert!(inside(f.page, size), "page leaves {size:?} for {s:?}");
            for part in &parts {
                assert!(!overlaps(f.page, *part), "page under {part:?} at {size:?} for {s:?}");
            }
        }
        if !f.fused {
            assert!(!overlaps(f.sites, f.bar), "parts overlap at {size:?} for {s:?}");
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
                                        check((width as f32, height), &s, sites, downloads);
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
    fn fused_bar_takes_one_strip_and_separate_bars_take_two() {
        let fused = frame((1280.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Fixed, Place::Middle), 5);
        assert!(fused.fused);
        assert_eq!(fused.sites, fused.bar);
        assert_eq!(fused.bar.h, BAR_THICK);
        let split = frame((1280.0, 800.0), &settings(Edge::Left, Edge::Bottom, BarStyle::Fixed, Place::Middle), 5);
        assert!(!split.fused);
        assert_eq!(split.sites, Area::new(0.0, 0.0, RAIL_THICK, 800.0));
        assert_eq!(split.bar, Area::new(RAIL_THICK, 800.0 - BAR_THICK, 1280.0 - RAIL_THICK, BAR_THICK));
        assert_eq!(split.page, Area::new(RAIL_THICK, 0.0, 1280.0 - RAIL_THICK, 800.0 - BAR_THICK));
    }

    #[test]
    fn fixed_page_gets_the_rest_and_floating_page_gets_all() {
        let fixed = frame((1000.0, 600.0), &settings(Edge::Top, Edge::Top, BarStyle::Fixed, Place::Middle), 3);
        assert_eq!(fixed.page, Area::new(0.0, BAR_THICK, 1000.0, 600.0 - BAR_THICK));
        let floating = frame((1000.0, 600.0), &settings(Edge::Top, Edge::Top, BarStyle::Floating, Place::Middle), 3);
        assert_eq!(floating.page, Area::new(0.0, 0.0, 1000.0, 600.0));
        assert_eq!(floating.bar.y, FLOAT_MARGIN);
    }

    #[test]
    fn floating_bar_is_capped_and_placed_along_its_edge() {
        let start = frame((2560.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Floating, Place::Start), 3);
        assert_eq!(start.bar.w, FLOAT_MAX);
        assert_eq!(start.bar.x, FLOAT_MARGIN);
        let end = frame((2560.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Floating, Place::End), 3);
        assert_eq!(end.bar.right(), 2560.0 - FLOAT_MARGIN);
        let middle = frame((2560.0, 800.0), &settings(Edge::Bottom, Edge::Bottom, BarStyle::Floating, Place::Middle), 3);
        assert!((middle.bar.x - (2560.0 - FLOAT_MAX) / 2.0).abs() < 0.01);
    }

    #[test]
    fn address_shrinks_before_the_sites_scroll() {
        let bar = Area::new(0.0, 0.0, 480.0, BAR_THICK);
        let few = bar_controls(bar, false, Some(2), false);
        let address = few.iter().find(|(c, _)| *c == Control::Address).expect("address").1;
        assert!(address.w > ADDRESS_MIN);
        let many = bar_controls(bar, false, Some(9), false);
        let region = many.iter().find(|(c, _)| *c == Control::Sites).expect("sites").1;
        let address = many.iter().find(|(c, _)| *c == Control::Address).expect("address").1;
        assert!(region.w < 9.0 * CELL);
        assert!(address.w >= ADDRESS_MIN - 0.01);
    }

    #[test]
    fn site_cells_scroll_and_clip_to_the_region() {
        let region = Area::new(0.0, 5.0, 3.0 * CELL, CELL);
        assert_eq!(site_cells(region, false, 3, 0.0).len(), 3);
        let scrolled = site_cells(region, false, 6, 10.0);
        assert_eq!(scrolled.first().map(|(i, _)| *i), Some(0));
        assert!(scrolled.iter().all(|(_, c)| c.clipped(region).w > 0.0));
        assert_eq!(max_site_scroll(region, false, 6), 3.0 * CELL);
        assert_eq!(max_site_scroll(region, false, 2), 0.0);
    }
}
