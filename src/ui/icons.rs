//! Icons drawn as paths on a 16 px grid: a 1.5 px stroke with round caps and joins.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, LineCap, LineJoin, Paint, PaintStyle, Path, PathCommand, Point};

use super::draw::Area;

/// The side of the grid an icon is drawn on, in pixels.
pub const SIZE: f32 = 16.0;
const STROKE: f32 = 1.5;

// Menu, Sidebar and Console belong to the toolbar buttons that come later.
#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Back,
    Forward,
    Reload,
    Stop,
    Minimize,
    Maximize,
    Restore,
    Close,
    Plus,
    ChevronDown,
    ChevronRight,
    Lock,
    Warning,
    Search,
    Download,
    Menu,
    Sidebar,
    Console,
    Globe,
}

/// One stroke: points in grid units, closed back to the first when `closed`.
struct Stroke {
    points: Vec<(f32, f32)>,
    closed: bool,
}

fn open(points: &[(f32, f32)]) -> Stroke {
    Stroke { points: points.to_vec(), closed: false }
}

fn closed(points: &[(f32, f32)]) -> Stroke {
    Stroke { points: points.to_vec(), closed: true }
}

/// Points along a circle at `(cx, cy)` from `from` to `to` degrees, clockwise on screen.
fn arc(cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Vec<(f32, f32)> {
    let steps = (((to - from).abs() / 12.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
            (cx + r * a.cos(), cy + r * a.sin())
        })
        .collect()
}

fn shapes(icon: Icon) -> Vec<Stroke> {
    match icon {
        Icon::Back => vec![open(&[(13.0, 8.0), (3.5, 8.0)]), open(&[(7.5, 4.0), (3.5, 8.0), (7.5, 12.0)])],
        Icon::Forward => vec![open(&[(3.0, 8.0), (12.5, 8.0)]), open(&[(8.5, 4.0), (12.5, 8.0), (8.5, 12.0)])],
        Icon::Reload => {
            // A three-quarter turn, ending in a corner that points the way it goes.
            let ring = arc(8.0, 8.0, 5.0, 60.0, 330.0);
            let (ex, ey) = ring.last().copied().unwrap_or((12.0, 5.0));
            vec![
                open(&ring),
                open(&[(ex, ey - 3.2), (ex, ey), (ex - 3.2, ey)]),
            ]
        }
        Icon::Stop => vec![open(&[(4.5, 4.5), (11.5, 11.5)]), open(&[(11.5, 4.5), (4.5, 11.5)])],
        Icon::Close => vec![open(&[(4.0, 4.0), (12.0, 12.0)]), open(&[(12.0, 4.0), (4.0, 12.0)])],
        Icon::Minimize => vec![open(&[(3.5, 8.5), (12.5, 8.5)])],
        Icon::Maximize => vec![closed(&[(3.5, 3.5), (12.5, 3.5), (12.5, 12.5), (3.5, 12.5)])],
        Icon::Restore => vec![
            open(&[(5.5, 3.5), (12.5, 3.5), (12.5, 10.5)]),
            closed(&[(3.5, 5.5), (10.5, 5.5), (10.5, 12.5), (3.5, 12.5)]),
        ],
        Icon::Plus => vec![open(&[(8.0, 3.5), (8.0, 12.5)]), open(&[(3.5, 8.0), (12.5, 8.0)])],
        Icon::ChevronDown => vec![open(&[(4.0, 6.5), (8.0, 10.5), (12.0, 6.5)])],
        Icon::ChevronRight => vec![open(&[(6.5, 4.0), (10.5, 8.0), (6.5, 12.0)])],
        Icon::Lock => {
            let mut shackle = vec![(5.5, 7.5), (5.5, 5.5)];
            shackle.extend(arc(8.0, 5.5, 2.5, 180.0, 360.0));
            shackle.push((10.5, 7.5));
            vec![
                closed(&[(3.5, 7.5), (12.5, 7.5), (12.5, 13.5), (3.5, 13.5)]),
                open(&shackle),
            ]
        }
        Icon::Warning => vec![
            closed(&[(8.0, 2.5), (14.0, 13.5), (2.0, 13.5)]),
            open(&[(8.0, 6.5), (8.0, 9.5)]),
            open(&[(8.0, 11.5), (8.0, 11.6)]),
        ],
        Icon::Search => vec![closed(&arc(7.0, 7.0, 4.5, 0.0, 360.0)), open(&[(10.3, 10.3), (13.5, 13.5)])],
        Icon::Download => vec![
            open(&[(8.0, 2.5), (8.0, 10.0)]),
            open(&[(4.5, 6.5), (8.0, 10.0), (11.5, 6.5)]),
            open(&[(3.0, 13.0), (13.0, 13.0)]),
        ],
        Icon::Menu => vec![
            open(&[(3.0, 4.5), (13.0, 4.5)]),
            open(&[(3.0, 8.0), (13.0, 8.0)]),
            open(&[(3.0, 11.5), (13.0, 11.5)]),
        ],
        Icon::Sidebar => vec![
            closed(&[(2.5, 3.0), (13.5, 3.0), (13.5, 13.0), (2.5, 13.0)]),
            open(&[(6.5, 3.0), (6.5, 13.0)]),
        ],
        Icon::Console => vec![open(&[(4.0, 5.5), (7.0, 8.0), (4.0, 10.5)]), open(&[(8.5, 11.0), (12.0, 11.0)])],
        Icon::Globe => {
            let meridian: Vec<(f32, f32)> = (0..=24)
                .map(|i| {
                    let a = (i as f32 * 15.0).to_radians();
                    (8.0 + 2.5 * a.cos(), 8.0 + 5.5 * a.sin())
                })
                .collect();
            vec![
                closed(&arc(8.0, 8.0, 5.5, 0.0, 360.0)),
                closed(&meridian),
                open(&[(2.5, 8.0), (13.5, 8.0)]),
            ]
        }
    }
}

fn paint(color: Color) -> Paint {
    Paint::new()
        .color(color)
        .style(PaintStyle::Stroke)
        .stroke_width(STROKE)
        .line_cap(LineCap::Round)
        .line_join(LineJoin::Round)
}

/// Draws the path `points` (in device pixels) with `paint`.
fn stroke_points(
    ctx: &mut dyn DrawingContext,
    points: &[Point],
    closed: bool,
    paint: &Paint,
) -> AureaResult<()> {
    let Some((first, rest)) = points.split_first() else {
        return Ok(());
    };
    let mut path = Path::new();
    path.commands.push(PathCommand::MoveTo(*first));
    path.commands.extend(rest.iter().map(|p| PathCommand::LineTo(*p)));
    if closed {
        path.commands.push(PathCommand::Close);
    }
    ctx.draw_path(&path, paint)
}

/// Maps grid points into `area`, centred at 16 px.
fn to_device(area: Area, points: &[(f32, f32)]) -> Vec<Point> {
    let x0 = area.x + (area.w - SIZE) / 2.0;
    let y0 = area.y + (area.h - SIZE) / 2.0;
    points.iter().map(|&(x, y)| Point::new(x0 + x, y0 + y)).collect()
}

/// `icon` centred in `area` at 16 px, in `color`.
pub fn draw(ctx: &mut dyn DrawingContext, area: Area, icon: Icon, color: Color) -> AureaResult<()> {
    let paint = paint(color);
    for stroke in shapes(icon) {
        stroke_points(ctx, &to_device(area, &stroke.points), stroke.closed, &paint)?;
    }
    Ok(())
}

/// A loading ring: a three-quarter arc centred in `area`, turned to `start` degrees.
pub fn spinner(ctx: &mut dyn DrawingContext, area: Area, start: f32, color: Color) -> AureaResult<()> {
    let ring = arc(8.0, 8.0, 5.5, start, start + 270.0);
    stroke_points(ctx, &to_device(area, &ring), false, &paint(color))
}
