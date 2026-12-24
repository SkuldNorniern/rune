//! Drawing helpers. Everything is in logical canvas pixels.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Font, Paint, PaintStyle, Path, PathCommand, Point, Rect};

/// Corner radius of rows, fields, buttons and chips, and of the page card.
pub const RADIUS: f32 = 8.0;
/// Corner radius of the page, at its top left only.
pub const PAGE_RADIUS: f32 = 12.0;
/// Corner radius of menus, popups, tooltips and the find bar.
pub const POPUP_RADIUS: f32 = 10.0;
/// Space between the page card and the window's edges.
pub const CARD_GAP: f32 = 6.0;
/// Width of the focus ring around the focused field.
pub const FOCUS_RING: f32 = 1.5;
/// How soft the shadows under cards and popups are, in pixels.
pub const SHADOW_BLUR: f32 = 8.0;

/// Every colour the window draws, by role. Chrome never names a colour
/// directly; it takes one of these.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    /// The sidebar and toolbar: one background for all the chrome.
    pub surface: Color,
    /// The page card, and Rune's own pages on it.
    pub page: Color,
    /// The selected tab, the selected workspace, menus and the find bar.
    pub raised: Color,
    /// Text fields.
    pub field: Color,
    pub hover: Color,
    pub pressed: Color,
    /// Outlines of fields and popups.
    pub border: Color,
    pub text: Color,
    /// Secondary text.
    pub dim: Color,
    /// Placeholders and quiet icons.
    pub faint: Color,
    pub accent: Color,
    /// Text and icons on the accent colour.
    pub on_accent: Color,
    pub error: Color,
    pub warn: Color,
    /// Private browsing and its profile.
    pub private: Color,
    pub shadow: Color,
    /// Translucent overlays such as scroll thumbs.
    pub scrim: Color,
    /// The dimming behind a card (settings): black in both themes.
    pub dimming: Color,
    /// Whether this is the dark theme.
    pub is_dark: bool,
}

impl Theme {
    pub const LIGHT: Self = Self {
        // Warm neutrals and the orange accent of the chosen look (plan/23, look 2).
        surface: Color::rgb(248, 247, 244),
        page: Color::rgb(255, 255, 255),
        raised: Color::rgb(255, 255, 255),
        field: Color::rgb(241, 239, 235),
        hover: Color::rgb(223, 219, 211),
        pressed: Color::rgb(216, 212, 204),
        border: Color::rgb(216, 212, 204),
        text: Color::rgb(28, 27, 25),
        dim: Color::rgb(111, 107, 100),
        faint: Color::rgb(118, 113, 105),
        accent: Color::rgb(194, 65, 12),
        on_accent: Color::rgb(255, 255, 255),
        error: Color::rgb(176, 46, 38),
        warn: Color::rgb(138, 85, 0),
        private: Color::rgb(116, 60, 180),
        shadow: Color::rgba(20, 24, 32, 46),
        scrim: Color::rgba(0, 0, 0, 70),
        dimming: Color::rgba(0, 0, 0, 97),
        is_dark: false,
    };

    pub const DARK: Self = Self {
        surface: Color::rgb(30, 28, 26),
        page: Color::rgb(25, 24, 23),
        raised: Color::rgb(38, 35, 33),
        field: Color::rgb(38, 35, 33),
        hover: Color::rgb(42, 39, 36),
        pressed: Color::rgb(52, 48, 44),
        border: Color::rgb(52, 48, 44),
        text: Color::rgb(240, 237, 232),
        dim: Color::rgb(152, 146, 137),
        faint: Color::rgb(163, 157, 148),
        accent: Color::rgb(251, 139, 75),
        on_accent: Color::rgb(28, 27, 25),
        error: Color::rgb(238, 112, 104),
        warn: Color::rgb(240, 190, 90),
        private: Color::rgb(190, 150, 255),
        shadow: Color::rgba(0, 0, 0, 120),
        scrim: Color::rgba(255, 255, 255, 90),
        dimming: Color::rgba(0, 0, 0, 97),
        is_dark: true,
    };

    /// The light or the dark theme.
    pub const fn of(dark: bool) -> Self {
        if dark { Self::DARK } else { Self::LIGHT }
    }
}

/// `mark` if it reads at 3:1 or more on `ground`, else black or white, whichever does.
pub fn mark_on(mark: Color, ground: Color) -> Color {
    let (m, g) = ((mark.r, mark.g, mark.b), (ground.r, ground.g, ground.b));
    if super::dock::contrast(m, g) >= 3.0 {
        mark
    } else {
        let (r, g, b) = super::dock::ink_for(g);
        Color::rgb(r, g, b)
    }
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

/// `c` with its alpha set to `alpha`: a translucent tint over whatever lies under it.
pub fn tint(c: Color, alpha: u8) -> Color {
    Color::rgba(c.r, c.g, c.b, alpha)
}

/// A profile's colour, the same wherever it is shown; private uses the theme's.
pub fn profile_color(theme: &Theme, profile: Option<crate::browser::ProfileId>) -> Color {
    const PALETTE: [Color; 6] = [
        Color::rgb(56, 104, 214),
        Color::rgb(30, 140, 100),
        Color::rgb(214, 110, 40),
        Color::rgb(190, 60, 110),
        Color::rgb(20, 140, 170),
        Color::rgb(150, 120, 30),
    ];
    match profile {
        None => theme.private,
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

    /// The smallest area holding both.
    pub fn union(&self, other: Area) -> Area {
        let x = self.x.min(other.x);
        let y = self.y.min(other.y);
        Area::new(x, y, self.right().max(other.right()) - x, self.bottom().max(other.bottom()) - y)
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// This area less `by` on every side.
    pub fn inset(&self, by: f32) -> Area {
        Area::new(self.x + by, self.y + by, (self.w - 2.0 * by).max(0.0), (self.h - 2.0 * by).max(0.0))
    }

    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.w, self.h)
    }

    /// The part of this area inside `other`; empty when they do not meet.
    pub fn clipped(&self, other: Area) -> Area {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        Area::new(x, y, (right - x).max(0.0), (bottom - y).max(0.0))
    }
}

pub fn fill_paint(c: Color) -> Paint {
    Paint::new().color(c).style(PaintStyle::Fill)
}

pub fn fill(ctx: &mut dyn DrawingContext, area: Area, c: Color) -> AureaResult<()> {
    ctx.draw_rect(area.rect(), &fill_paint(c))
}

/// `area` filled with corners of `radius`.
pub fn round(ctx: &mut dyn DrawingContext, area: Area, radius: f32, c: Color) -> AureaResult<()> {
    ctx.draw_round_rect(area.rect(), radius, &fill_paint(c))
}

/// The outline of `area` with corners of `radius`, drawn inside the area.
pub fn round_outline(
    ctx: &mut dyn DrawingContext,
    area: Area,
    radius: f32,
    width: f32,
    c: Color,
) -> AureaResult<()> {
    let inset = width / 2.0;
    let rect = Rect::new(
        area.x + inset,
        area.y + inset,
        (area.w - width).max(0.0),
        (area.h - width).max(0.0),
    );
    let paint = Paint::new()
        .color(c)
        .style(PaintStyle::Stroke)
        .stroke_width(width);
    ctx.draw_round_rect(rect, (radius - inset).max(0.0), &paint)
}

/// A soft shadow under `area`, as a card or popup casts it.
pub fn shadow(ctx: &mut dyn DrawingContext, area: Area, radius: f32, c: Color) -> AureaResult<()> {
    ctx.draw_shadow(area.rect(), radius, SHADOW_BLUR, c)
}

/// The outline of `area` with each corner rounded only where its flag is set, in the order
/// top left, top right, bottom right, bottom left. A square corner is a plain right angle.
fn corner_path(area: Area, radius: f32, corners: [bool; 4]) -> Path {
    let r = radius.min(area.w / 2.0).min(area.h / 2.0).max(0.0);
    let [tl, tr, br, bl] = corners.map(|c| if c { r } else { 0.0 });
    let k = |r: f32| r * 0.552_284_8;
    let (x0, y0, x1, y1) = (area.x, area.y, area.x + area.w, area.y + area.h);
    let p = Point::new;
    let mut path = Path::new();
    path.commands.push(PathCommand::MoveTo(p(x0 + tl, y0)));
    path.commands.push(PathCommand::LineTo(p(x1 - tr, y0)));
    if tr > 0.0 {
        path.commands.push(PathCommand::CubicTo(p(x1 - tr + k(tr), y0), p(x1, y0 + tr - k(tr)), p(x1, y0 + tr)));
    }
    path.commands.push(PathCommand::LineTo(p(x1, y1 - br)));
    if br > 0.0 {
        path.commands.push(PathCommand::CubicTo(p(x1, y1 - br + k(br)), p(x1 - br + k(br), y1), p(x1 - br, y1)));
    }
    path.commands.push(PathCommand::LineTo(p(x0 + bl, y1)));
    if bl > 0.0 {
        path.commands.push(PathCommand::CubicTo(p(x0 + bl - k(bl), y1), p(x0, y1 - bl + k(bl)), p(x0, y1 - bl)));
    }
    path.commands.push(PathCommand::LineTo(p(x0, y0 + tl)));
    if tl > 0.0 {
        path.commands.push(PathCommand::CubicTo(p(x0, y0 + tl - k(tl)), p(x0 + tl - k(tl), y0), p(x0 + tl, y0)));
    }
    path.commands.push(PathCommand::Close);
    path
}

/// Fills `area` with `c`, rounding only the corners flagged in `corners` (see `corner_path`).
pub fn round_corners(ctx: &mut dyn DrawingContext, area: Area, radius: f32, corners: [bool; 4], c: Color) -> AureaResult<()> {
    ctx.draw_path(&corner_path(area, radius, corners), &fill_paint(c))
}

/// Clips to `area` with only the flagged corners rounded (see `corner_path`).
pub fn clip_corners(ctx: &mut dyn DrawingContext, area: Area, radius: f32, corners: [bool; 4]) -> AureaResult<()> {
    ctx.clip_path(&corner_path(area, radius, corners))
}

/// Clips what follows to `area` with rounded corners. Pair with `ctx.save()` and `ctx.restore()`.
pub fn clip_round(ctx: &mut dyn DrawingContext, area: Area, radius: f32) -> AureaResult<()> {
    ctx.clip_path(&Path::rounded_rect(area.rect(), radius))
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
pub fn fit(ctx: &mut dyn DrawingContext, s: &str, width: f32, font: &Font) -> AureaResult<String> {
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

#[cfg(test)]
mod tests {
    use super::*;

    /// WCAG relative luminance of an opaque colour.
    fn luminance(c: Color) -> f64 {
        let lin = |v: u8| {
            let v = f64::from(v) / 255.0;
            if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
    }

    /// WCAG contrast ratio between two opaque colours.
    fn contrast(a: Color, b: Color) -> f64 {
        let (la, lb) = (luminance(a), luminance(b));
        (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
    }

    /// Text colours against the surfaces they sit on, with the least ratio each needs.
    fn text_pairs(t: &Theme) -> Vec<(&'static str, Color, Color, f64)> {
        let backgrounds = [
            ("surface", t.surface),
            ("page", t.page),
            ("raised", t.raised),
            ("field", t.field),
            ("hover", t.hover),
            ("pressed", t.pressed),
        ];
        let mut pairs = Vec::new();
        for (_, bg) in backgrounds {
            pairs.push(("text", t.text, bg, 4.5));
            pairs.push(("dim", t.dim, bg, 3.0));
            pairs.push(("faint", t.faint, bg, 3.0));
        }
        for bg in [t.surface, t.page, t.field] {
            pairs.push(("error", t.error, bg, 4.5));
            pairs.push(("warn", t.warn, bg, 4.5));
            pairs.push(("accent", t.accent, bg, 4.5));
        }
        pairs.push(("private", t.private, t.surface, 4.5));
        pairs.push(("on_accent", t.on_accent, t.accent, 4.5));
        pairs
    }

    #[test]
    fn both_themes_keep_text_readable() {
        for (name, theme) in [("light", Theme::LIGHT), ("dark", Theme::DARK)] {
            for (role, ink, bg, least) in text_pairs(&theme) {
                let ratio = contrast(ink, bg);
                assert!(ratio >= least, "{name} {role} on background is {ratio:.2}:1, needs {least}:1");
            }
        }
    }

    #[test]
    fn the_system_choice_picks_a_theme() {
        assert_eq!(Theme::of(false), Theme::LIGHT);
        assert_eq!(Theme::of(true), Theme::DARK);
    }

    #[test]
    fn clipping_an_area_keeps_only_the_overlap() {
        let a = Area::new(0.0, 0.0, 10.0, 10.0);
        assert_eq!(a.clipped(Area::new(5.0, 5.0, 10.0, 10.0)), Area::new(5.0, 5.0, 5.0, 5.0));
        assert_eq!(a.clipped(Area::new(20.0, 0.0, 5.0, 5.0)).w, 0.0);
    }
}

/// The colour of a site with no icon: picked from the host name, so a site
/// always gets the same one.
pub fn site_color(host: &str) -> Color {
    const PALETTE: [Color; 8] = [
        Color::rgb(56, 104, 214),
        Color::rgb(30, 140, 100),
        Color::rgb(214, 110, 40),
        Color::rgb(190, 60, 110),
        Color::rgb(20, 140, 170),
        Color::rgb(150, 120, 30),
        Color::rgb(120, 80, 200),
        Color::rgb(200, 70, 70),
    ];
    // FNV-1a: the same for every build, unlike the standard hasher.
    let hash = host.bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    PALETTE[(hash % PALETTE.len() as u64) as usize]
}

#[cfg(test)]
mod palette_tests {
    use super::Theme;
    use crate::ui::dock::contrast;

    #[test]
    fn ink_follows_the_fill_it_is_drawn_on() {
        use crate::ui::dock::ink_for;
        for theme in [Theme::LIGHT, Theme::DARK] {
            // The address field and the count badge keep the theme's own inks on their own fills.
            assert!(contrast((theme.text.r, theme.text.g, theme.text.b), (theme.page.r, theme.page.g, theme.page.b)) >= 4.5);
            assert!(contrast((theme.dim.r, theme.dim.g, theme.dim.b), (theme.field.r, theme.field.g, theme.field.b)) >= 4.5);
        }
        // A blended bar: its ink is picked against the page colour it is drawn on, light or dark.
        for page in [(43, 90, 140), (255, 255, 255), (27, 36, 48), (244, 234, 217), (251, 139, 75)] {
            assert!(contrast(ink_for(page), page) >= 4.5, "{page:?}");
        }
    }

    #[test]
    fn text_on_the_accent_reads_at_four_and_a_half_to_one() {
        // Light: white on #c2410c; dark: #1c1b19 on #fb8b4b.
        assert!(contrast((255, 255, 255), (194, 65, 12)) >= 4.5);
        assert!(contrast((28, 27, 25), (251, 139, 75)) >= 4.5);
    }
}

#[cfg(test)]
mod mark_tests {
    use super::{Color, mark_on};
    use crate::ui::dock::contrast;

    #[test]
    fn a_mark_reads_at_three_to_one_on_every_ground_it_is_drawn_on() {
        let grounds = [(43, 90, 140), (255, 255, 255), (25, 24, 23), (30, 28, 26), (120, 120, 120), (248, 247, 244)];
        for accent in [(194, 65, 12), (251, 139, 75)] {
            for ground in grounds {
                let mark = mark_on(Color::rgb(accent.0, accent.1, accent.2), Color::rgb(ground.0, ground.1, ground.2));
                let m = (mark.r, mark.g, mark.b);
                assert!(contrast(m, ground) >= 3.0, "{m:?} on {ground:?} reads below 3:1");
            }
        }
    }
}
