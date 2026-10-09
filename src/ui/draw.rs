//! Drawing helpers. Everything is in logical canvas pixels.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Font, Paint, PaintStyle, Point, Rect};

pub mod color {
    use aurea::render::Color;

    pub const SIDEBAR: Color = Color::rgb(236, 238, 241);
    pub const TOOLBAR: Color = Color::rgb(247, 248, 250);
    pub const PAGE: Color = Color::rgb(255, 255, 255);
    pub const BORDER: Color = Color::rgb(216, 219, 224);
    pub const HOVER: Color = Color::rgb(223, 226, 231);
    pub const SELECTED: Color = Color::rgb(255, 255, 255);
    pub const FIELD: Color = Color::rgb(255, 255, 255);
    pub const ACCENT: Color = Color::rgb(56, 104, 214);
    pub const TEXT: Color = Color::rgb(30, 32, 36);
    pub const DIM: Color = Color::rgb(96, 101, 110);
    pub const FAINT: Color = Color::rgb(160, 165, 173);
    pub const ERROR: Color = Color::rgb(190, 40, 36);
    pub const WARN: Color = Color::rgb(176, 100, 0);
    pub const PRIVATE: Color = Color::rgb(128, 72, 200);
}

/// `a` blended towards `b` by `t` (0..1).
pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| {
        let v = f32::from(x) + (f32::from(y) - f32::from(x)) * t;
        v.round().clamp(0.0, 255.0) as u8
    };
    Color::rgb(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b))
}

/// A steady colour for a site, from its host name.
pub fn site_color(host: &str) -> Color {
    const PALETTE: [Color; 8] = [
        Color::rgb(66, 133, 244),
        Color::rgb(219, 68, 55),
        Color::rgb(15, 157, 88),
        Color::rgb(171, 71, 188),
        Color::rgb(0, 150, 136),
        Color::rgb(239, 108, 0),
        Color::rgb(92, 107, 192),
        Color::rgb(124, 140, 40),
    ];
    let hash = host.bytes().fold(2_166_136_261u32, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(16_777_619)
    });
    PALETTE[(hash % PALETTE.len() as u32) as usize]
}

/// A profile's colour, the same wherever it is shown; private is purple.
pub fn profile_color(profile: Option<crate::browser::ProfileId>) -> Color {
    const PALETTE: [Color; 6] = [
        Color::rgb(56, 104, 214),
        Color::rgb(30, 140, 100),
        Color::rgb(214, 110, 40),
        Color::rgb(190, 60, 110),
        Color::rgb(20, 140, 170),
        Color::rgb(150, 120, 30),
    ];
    match profile {
        None => color::PRIVATE,
        Some(p) => PALETTE[(p.get().saturating_sub(1) % PALETTE.len() as u64) as usize],
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Area {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.w, self.h)
    }
}

pub fn fill_paint(c: Color) -> Paint {
    Paint::new().color(c).style(PaintStyle::Fill)
}

pub fn fill(ctx: &mut dyn DrawingContext, area: Area, c: Color) -> AureaResult<()> {
    ctx.draw_rect(area.rect(), &fill_paint(c))
}

pub fn outline(ctx: &mut dyn DrawingContext, area: Area, width: f32, c: Color) -> AureaResult<()> {
    let paint = Paint::new()
        .color(c)
        .style(PaintStyle::Stroke)
        .stroke_width(width);
    ctx.draw_rect(area.rect(), &paint)
}

/// `s` with its top-left at (`x`, `y`).
pub fn text(
    ctx: &mut dyn DrawingContext,
    s: &str,
    x: f32,
    y: f32,
    font: &Font,
    c: Color,
) -> AureaResult<()> {
    ctx.draw_text_with_font(s, Point::new(x, y + font.size * 0.8), font, &fill_paint(c))
}

/// `s` left-aligned and vertically centred in `area`, cut with an ellipsis
/// to fit.
pub fn label(
    ctx: &mut dyn DrawingContext,
    s: &str,
    area: Area,
    font: &Font,
    c: Color,
) -> AureaResult<()> {
    let shown = fit(ctx, s, area.w, font)?;
    let y = area.y + (area.h - font.size) / 2.0;
    text(ctx, &shown, area.x, y, font, c)
}

pub fn centred(
    ctx: &mut dyn DrawingContext,
    s: &str,
    area: Area,
    font: &Font,
    c: Color,
) -> AureaResult<()> {
    let w = ctx.measure_text(s, font)?.width;
    let x = area.x + (area.w - w).max(0.0) / 2.0;
    let y = area.y + (area.h - font.size) / 2.0;
    text(ctx, s, x, y, font, c)
}

/// The longest prefix of `s` that fits `width`, with "…" when cut.
fn fit(ctx: &mut dyn DrawingContext, s: &str, width: f32, font: &Font) -> AureaResult<String> {
    if ctx.measure_text(s, font)?.width <= width {
        return Ok(s.to_string());
    }
    let chars: Vec<char> = s.chars().collect();
    let (mut lo, mut hi) = (0, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let candidate: String = chars[..mid].iter().chain(['…'].iter()).collect();
        if ctx.measure_text(&candidate, font)?.width <= width {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    Ok(chars[..lo].iter().chain(['…'].iter()).collect())
}
