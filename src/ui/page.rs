//! Paints a Celeris display list into the page area.

use aurea::AureaResult;
use aurea::render::{Brush, Color, ConicGradient, DrawingContext, FillRule, Font, GradientStop, LinearGradient, Paint, Path, PathCommand, Point, RadialGradient, Rect, Transform};
use celeris::rendering::{BackgroundFill, DisplayItem, DisplayList, GradientShape};

use crate::engine::celeris::media::{Media, Screen};
use crate::engine::celeris::picture::Picture;

use super::draw::{self, Area, Theme};

// The page's own colours: a web page keeps its light look whatever the window's theme.
const PAGE_WHITE: Color = Color::rgb(255, 255, 255);
const PLACEHOLDER: Color = Color::rgb(210, 214, 220);
const ALT_TEXT: Color = Color::rgb(84, 90, 100);
const BUTTON_FACE: Color = Color::rgb(247, 248, 250);
const BUTTON_EDGE: Color = Color::rgb(216, 219, 224);
const BUTTON_INK: Color = Color::rgb(30, 32, 36);
const THUMB_WIDTH: f32 = 4.0;

/// The `href` of the link at `point`, in page content coordinates.
pub fn link_at(list: &DisplayList, point: (f32, f32)) -> Option<&str> {
    list.items().iter().rev().find_map(|item| match item {
        DisplayItem::Link {
            href,
            x,
            y,
            width,
            height,
        } if Area::new(*x, *y, *width, *height).contains(point) => Some(href.as_str()),
        _ => None,
    })
}

/// The source of the image under `point` in a frame, if any.
pub fn image_at(list: &DisplayList, point: (f32, f32)) -> Option<&str> {
    list.items().iter().rev().find_map(|item| match item {
        DisplayItem::Image { url, x, y, width, height, .. } if Area::new(*x, *y, *width, *height).contains(point) => Some(url.as_str()),
        _ => None,
    })
}

/// A form control of the page, from the frame the engine drew.
#[derive(Clone, Debug)]
pub struct Control {
    pub node: usize,
    pub kind: celeris::rendering::ControlKind,
    pub value: String,
    /// In page content coordinates.
    pub area: Area,
}

/// The form control at `point`, in page content coordinates.
pub fn control_at(list: &DisplayList, point: (f32, f32)) -> Option<Control> {
    list.items().iter().rev().find_map(|item| match item {
        DisplayItem::Control { node, kind, value, x, y, width, height }
            if Area::new(*x, *y, *width, *height).contains(point) =>
        {
            Some(Control { node: *node, kind: *kind, value: value.clone(), area: Area::new(*x, *y, *width, *height) })
        }
        _ => None,
    })
}

/// Paints `list` scrolled by `scroll` with its viewport at `area`. It goes on over the rest of
/// `ground`, which holds `area`, and is clipped to that.
pub fn paint(
    ctx: &mut dyn DrawingContext,
    area: Area,
    ground: Area,
    list: &DisplayList,
    images: Option<&crate::engine::celeris::PageImages>,
    mut videos: Option<(&mut Screen, &Media)>,
    scroll: f32,
    family: &str,
) -> AureaResult<()> {
    draw::fill(ctx, ground, PAGE_WHITE)?;
    if ground != area
        && let Some(canvas) = list.canvas()
    {
        draw::fill(ctx, ground, color(canvas))?;
    }
    let small = Font::new(family, 12.0);
    let (top, bottom) = (scroll + ground.y - area.y, scroll + ground.bottom() - area.y);

    ctx.save()?;
    draw::clip_round(ctx, ground, 0.0)?;
    ctx.translate(area.x, area.y - scroll)?;
    let mut result = Ok(());
    // Inside a transformed group the item's position is in layout coordinates, not on the
    // screen, so the culling window does not apply there.
    let mut depth = 0usize;
    // The opacity of the open groups, each with the ones around it.
    let mut fades: Vec<f32> = Vec::new();
    for item in list.items() {
        match item {
            DisplayItem::PushOpacity { opacity } => {
                let fade = fades.last().copied().unwrap_or(1.0) * opacity;
                fades.push(fade);
                ctx.save()?;
                ctx.set_alpha(fade)?;
                continue;
            }
            DisplayItem::PopOpacity => {
                fades.pop();
                ctx.restore()?;
                continue;
            }
            DisplayItem::Video { player, x, y, width, height } => {
                let shows = depth > 0 || (y + height >= top && *y <= bottom);
                if let Some((screen, media)) = videos.as_mut().filter(|_| shows) {
                    screen.paint(ctx, media, *player, Rect::new(*x, *y, *width, *height))?;
                }
                continue;
            }
            _ => {}
        }
        let fade = fades.last().copied().unwrap_or(1.0);
        // Nothing of a clear group shows, only what keeps the canvas state paired still counts.
        if fade < 0.004 && !matches!(item, DisplayItem::PushTransform { .. } | DisplayItem::PopTransform | DisplayItem::Clip { .. } | DisplayItem::ClipRound { .. } | DisplayItem::ClipPath { .. } | DisplayItem::Unclip) {
            continue;
        }
        let (lo, hi) = if depth > 0 { (f32::MIN, f32::MAX) } else { (top, bottom) };
        result = item_paint(ctx, item, images, lo, hi, family, &small, fade);
        if result.is_err() {
            break;
        }
        match item {
            DisplayItem::PushTransform { .. } => depth += 1,
            DisplayItem::PopTransform => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    ctx.restore()?;
    result
}

/// A CSS colour as an Aurea one.
fn color(c: celeris::rendering::Color) -> Color {
    let (r, g, b, a) = c.rgba();
    Color::rgba(r, g, b, a)
}

/// Adds `rect` with its own radius at each corner: top left, top right, bottom right, bottom left.
fn push_round(path: &mut Path, rect: Rect, [tl, tr, br, bl]: [f32; 4]) {
    // How far a cubic's control point sits from the corner's end, for a quarter circle.
    const PULL: f32 = 1.0 - 0.552_284_8;
    let (l, t, r, b) = (rect.x, rect.y, rect.x + rect.width, rect.y + rect.height);
    let at = Point::new;
    path.commands.extend([
        PathCommand::MoveTo(at(l + tl, t)),
        PathCommand::LineTo(at(r - tr, t)),
        PathCommand::CubicTo(at(r - tr * PULL, t), at(r, t + tr * PULL), at(r, t + tr)),
        PathCommand::LineTo(at(r, b - br)),
        PathCommand::CubicTo(at(r, b - br * PULL), at(r - br * PULL, b), at(r - br, b)),
        PathCommand::LineTo(at(l + bl, b)),
        PathCommand::CubicTo(at(l + bl * PULL, b), at(l, b - bl * PULL), at(l, b - bl)),
        PathCommand::LineTo(at(l, t + tl)),
        PathCommand::CubicTo(at(l, t + tl * PULL), at(l + tl * PULL, t), at(l + tl, t)),
        PathCommand::Close,
    ]);
}

fn round_path(rect: Rect, radii: [f32; 4]) -> Path {
    let mut path = Path::new();
    push_round(&mut path, rect, radii);
    path
}

fn fill_round(ctx: &mut dyn DrawingContext, rect: Rect, radii: [f32; 4], paint: &Paint) -> AureaResult<()> {
    if radii.iter().all(|r| *r == radii[0]) {
        return ctx.draw_round_rect(rect, radii[0], paint);
    }
    ctx.draw_path(&round_path(rect, radii), paint)
}

/// A box shadow. The outer kind never shows under the box itself, which may be see-through.
fn shadow(
    ctx: &mut dyn DrawingContext,
    rect: Rect,
    radii: [f32; 4],
    offset: (f32, f32),
    (blur, spread): (f32, f32),
    color: Color,
    inset: bool,
) -> AureaResult<()> {
    let grow = if inset { -spread } else { spread };
    let shape = Rect::new(rect.x - grow, rect.y - grow, (rect.width + 2.0 * grow).max(0.0), (rect.height + 2.0 * grow).max(0.0));
    let shape_radii = radii.map(|r| if r > 0.0 { (r + grow).max(0.0) } else { 0.0 });
    let reach = 2.0 * blur + spread.abs() + offset.0.abs().max(offset.1.abs()) + 2.0;
    let around = Rect::new(rect.x - reach, rect.y - reach, rect.width + 2.0 * reach, rect.height + 2.0 * reach);
    let ring = |hole: Rect, radii: [f32; 4]| {
        let mut path = Path::rounded_rect(around, 0.0);
        push_round(&mut path, hole, radii);
        path.fill_rule = FillRule::EvenOdd;
        path
    };
    ctx.save()?;
    let clip = if inset { round_path(rect, radii) } else { ring(rect, radii) };
    let painted = ctx.clip_path(&clip).and_then(|()| {
        // CSS gives twice the sigma of the blur.
        if inset {
            ctx.draw_shadow_path(&ring(shape, shape_radii), Point::new(offset.0, offset.1), blur / 2.0, color)
        } else if shape.width <= 0.0 || shape.height <= 0.0 {
            Ok(())
        } else {
            ctx.draw_shadow_path(&round_path(shape, shape_radii), Point::new(offset.0, offset.1), blur / 2.0, color)
        }
    });
    ctx.restore()?;
    painted
}

/// Below this many pixels a side, a repeated picture is joined into a larger one first.
const SMALL_TILE: f32 = 32.0;

/// Paints one background layer: its tile, repeated over `area` where that is in view.
#[allow(clippy::too_many_arguments)]
fn background(
    ctx: &mut dyn DrawingContext,
    area: Rect,
    radii: [f32; 4],
    [tx, ty, mut tw, mut th]: [f32; 4],
    repeat: [bool; 2],
    fill: &BackgroundFill,
    family: &str,
    images: Option<&crate::engine::celeris::PageImages>,
    (top, bottom): (f32, f32),
    fade: f32,
) -> AureaResult<()> {
    use crate::engine::celeris::PageImage;
    let mut joined = None;
    let picture = match fill {
        BackgroundFill::Image { url, .. } => match images.and_then(|i| i.get(url)).map(AsRef::as_ref) {
            Some(picture) => Some(picture),
            None => return Ok(()),
        },
        BackgroundFill::Gradient(_) => None,
    };
    if let Some(PageImage::Raster(image)) = picture {
        let copies = |repeat: bool, size: f32| if repeat && size < SMALL_TILE { (SMALL_TILE / size.max(0.5)).ceil() as u32 } else { 1 };
        let (nx, ny) = (copies(repeat[0], tw), copies(repeat[1], th));
        if nx * ny > 1 {
            joined = Some(join_tiles(image, nx, ny));
            tw *= nx as f32;
            th *= ny as f32;
        }
    }
    let first = |repeat: bool, at: f32, size: f32, from: f32| if repeat { at - ((at - from) / size).ceil() * size } else { at };
    let (from, to) = (area.y.max(top), (area.y + area.height).min(bottom));
    let (x0, y0) = (first(repeat[0], area.x + tx, tw, area.x), first(repeat[1], area.y + ty, th, from));
    let covered = x0 <= area.x && y0 <= from && x0 + tw >= area.x + area.width && y0 + th >= to;
    let exact = !repeat[1] && !repeat[0] && tx == 0.0 && ty == 0.0 && tw == area.width && th == area.height;
    let gradient = picture.is_none();
    ctx.save()?;
    let clipped = if radii != [0.0; 4] {
        ctx.clip_path(&round_path(area, radii))
    } else if exact {
        Ok(())
    } else {
        ctx.clip_rect(area)
    };
    let mut result = clipped.and_then(|()| match fill {
        BackgroundFill::Image { opacity, .. } if *opacity < 1.0 => ctx.set_alpha(*opacity * fade),
        _ => Ok(()),
    });
    let mut y = y0;
    while result.is_ok() && y < to {
        let mut x = x0;
        while result.is_ok() && x < area.x + area.width {
            let dest = Rect::new(x, y, tw, th);
            result = match (picture, fill) {
                (Some(PageImage::Raster(image)), _) => ctx.draw_image_rect(joined.as_ref().unwrap_or(image), dest),
                (Some(PageImage::Vector(vector)), _) => vector.draw(ctx, dest, Color::rgb(0, 0, 0), family),
                (None, BackgroundFill::Gradient(g)) => paint_gradient(ctx, g, dest),
                _ => Ok(()),
            };
            if !repeat[0] || (covered && gradient) {
                break;
            }
            x += tw;
        }
        if !repeat[1] {
            break;
        }
        y += th;
    }
    ctx.restore()?;
    result
}

/// `image` repeated `nx` by `ny` times, as one image.
fn join_tiles(image: &aurea::render::Image, nx: u32, ny: u32) -> aurea::render::Image {
    let row = image.width as usize * 4;
    let mut data = Vec::with_capacity(image.data.len() * (nx * ny) as usize);
    for _ in 0..ny {
        for line in image.data.chunks_exact(row.max(1)) {
            for _ in 0..nx {
                data.extend_from_slice(line);
            }
        }
    }
    aurea::render::Image::new((image.width * nx, image.height * ny), data)
}

fn paint_gradient(ctx: &mut dyn DrawingContext, gradient: &celeris::rendering::Gradient, dest: Rect) -> AureaResult<()> {
    let stops: Vec<GradientStop> = gradient.stops.iter().map(|(at, c)| GradientStop::new(*at, color(*c))).collect();
    let at = |(x, y): (f32, f32)| Point::new(dest.x + x, dest.y + y);
    let brush: Brush = match gradient.shape {
        GradientShape::Linear { start, end } => LinearGradient::new(at(start), at(end)).with_stops(&stops).premultiplied(true).into(),
        GradientShape::Radial { center, radius: (rx, ry) } => {
            // An ellipse is a circle, squashed about its centre.
            let c = at(center);
            let squash = Transform::scale(1.0, ry / rx).multiply(Transform::translate(c.x, c.y));
            RadialGradient::new(Point::new(0.0, 0.0), rx).with_stops(&stops).premultiplied(true).transform(squash).into()
        }
        // Aurea counts angles from the right.
        GradientShape::Conic { center, from } => ConicGradient::new(at(center), from - std::f32::consts::FRAC_PI_2).with_stops(&stops).premultiplied(true).into(),
    };
    ctx.draw_rect(dest, &Paint::new().brush(brush))
}

/// The thin scroll thumb at the card's right edge, when the page is taller than the card.
pub fn scroll_thumb(
    ctx: &mut dyn DrawingContext,
    area: Area,
    list: &DisplayList,
    scroll: f32,
    theme: &Theme,
) -> AureaResult<()> {
    let content = list.height();
    if content <= area.h || area.h <= 0.0 {
        return Ok(());
    }
    const INSET: f32 = 4.0;
    let track = (area.h - 2.0 * INSET).max(0.0);
    let thumb_h = (area.h / content * track).max(24.0).min(track);
    let fraction = (scroll / (content - area.h)).clamp(0.0, 1.0);
    let thumb_y = area.y + INSET + fraction * (track - thumb_h);
    let thumb = Area::new(area.right() - THUMB_WIDTH - INSET, thumb_y, THUMB_WIDTH, thumb_h);
    draw::round(ctx, thumb, THUMB_WIDTH / 2.0, theme.scrim)
}

fn item_paint(
    ctx: &mut dyn DrawingContext,
    item: &DisplayItem,
    images: Option<&crate::engine::celeris::PageImages>,
    top: f32,
    bottom: f32,
    family: &str,
    small: &Font,
    fade: f32,
) -> AureaResult<()> {
    let visible = |y: f32, h: f32| y + h >= top && y <= bottom;
    match item {
        DisplayItem::Rectangle {
            x,
            y,
            width,
            height,
            color: c,
        } => {
            let (r, g, b, a) = c.rgba();
            if *width <= 0.0 || *height <= 0.0 || a == 0 || !visible(*y, *height) {
                return Ok(());
            }
            draw::fill(
                ctx,
                Area::new(*x, *y, *width, *height),
                Color::rgba(r, g, b, a),
            )
        }
        DisplayItem::Text {
            content,
            x,
            y,
            color: c,
            style,
        } => {
            if !visible(*y, style.line_height.max(style.size)) {
                return Ok(());
            }
            let (r, g, b, a) = c.rgba();
            let paint = draw::fill_paint(Color::rgba(r, g, b, a));
            let mut x = *x;
            crate::engine::celeris::page_text(content, style, family, |part, font, more| {
                let at = Point::new(x, *y + font.size * 0.8);
                if more {
                    x += aurea::render::measure_text(part, font)?.width + style.tracking * part.chars().count() as f32;
                }
                if style.tracking != 0.0 {
                    return ctx.draw_text_tracked(part, at, font, &paint, None, style.tracking);
                }
                ctx.draw_text_with_font(part, at, font, &paint)
            })
        }
        DisplayItem::Image {
            url,
            x,
            y,
            width,
            height,
            alt,
            ..
        } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            let dest = aurea::render::Rect::new(*x, *y, *width, *height);
            match images.and_then(|i| i.get(url)).map(AsRef::as_ref) {
                Some(crate::engine::celeris::PageImage::Raster(image)) => return ctx.draw_image_rect(image, dest),
                Some(crate::engine::celeris::PageImage::Vector(vector)) => return vector.draw(ctx, dest, Color::rgb(0, 0, 0), family),
                _ => {}
            }
            // Not decoded (yet): outline the box and show the alt text.
            if alt.is_empty() {
                return Ok(());
            }
            let area = Area::new(*x, *y, width.max(1.0), height.max(1.0));
            draw::outline(ctx, area, 1.0, PLACEHOLDER)?;
            draw::text(ctx, alt, area.x + 4.0, area.y + 4.0, small, ALT_TEXT)
        }
        DisplayItem::Canvas { pixels: Some(pixels), x, y, width, height, .. } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            ctx.draw_image_rect(&canvas_image(pixels), Rect::new(*x, *y, *width, *height))
        }
        DisplayItem::Canvas { .. } => Ok(()),
        // Link regions are for hit testing; underlines come as rectangles.
        DisplayItem::Link { .. } | DisplayItem::Control { .. } | DisplayItem::Video { .. } => Ok(()),
        DisplayItem::RoundedBox {
            x,
            y,
            width,
            height,
            radii,
            fill,
            border,
            border_color,
        } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            let rect = aurea::render::Rect::new(*x, *y, *width, *height);
            if let Some(fill) = fill {
                let (r, g, b, a) = fill.rgba();
                fill_round(ctx, rect, *radii, &draw::fill_paint(Color::rgba(r, g, b, a)))?;
            }
            if *border > 0.0 {
                let (r, g, b, a) = border_color.rgba();
                let inset = aurea::render::Rect::new(x + border / 2.0, y + border / 2.0, width - border, height - border);
                let paint = aurea::render::Paint::new()
                    .color(Color::rgba(r, g, b, a))
                    .style(aurea::render::PaintStyle::Stroke)
                    .stroke_width(*border);
                fill_round(ctx, inset, radii.map(|r| (r - border / 2.0).max(0.0)), &paint)?;
            }
            Ok(())
        }
        DisplayItem::Mask {
            url,
            x,
            y,
            width,
            height,
            color: c,
            ..
        } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            // Not decoded (yet): nothing, since a filled box would be wrong.
            let (r, g, b, a) = c.rgba();
            match images.and_then(|i| i.get(&crate::engine::celeris::mask_key(url))).map(AsRef::as_ref) {
                Some(crate::engine::celeris::PageImage::Vector(vector)) => {
                    vector.draw(ctx, aurea::render::Rect::new(*x, *y, *width, *height), Color::rgba(r, g, b, a), family)
                }
                Some(crate::engine::celeris::PageImage::Raster(image)) => {
                    let tinted = crate::engine::celeris::tint_mask(image, [r, g, b, a]);
                    ctx.draw_image_rect(&tinted, aurea::render::Rect::new(*x, *y, *width, *height))
                }
                _ => Ok(()),
            }
        }
        DisplayItem::Vector {
            markup,
            x,
            y,
            width,
            height,
            color: c,
        } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            let (r, g, b, a) = c.rgba();
            with_vector(markup, |vector| vector.draw(ctx, aurea::render::Rect::new(*x, *y, *width, *height), Color::rgba(r, g, b, a), family))
        }
        DisplayItem::Clip {
            x,
            y,
            width,
            height,
        } => {
            ctx.save()?;
            ctx.clip_rect(aurea::render::Rect::new(*x, *y, *width, *height))
        }
        DisplayItem::ClipPath { points } => {
            let mut path = Path::new();
            for (i, (x, y)) in points.iter().enumerate() {
                let at = Point::new(*x, *y);
                path.commands.push(if i == 0 { PathCommand::MoveTo(at) } else { PathCommand::LineTo(at) });
            }
            path.commands.push(PathCommand::Close);
            ctx.save()?;
            ctx.clip_path(&path)
        }
        DisplayItem::ClipRound { x, y, width, height, radii } => {
            ctx.save()?;
            ctx.clip_path(&round_path(Rect::new(*x, *y, *width, *height), *radii))
        }
        DisplayItem::Background { x, y, width, height, radii, tile, repeat, fill } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            let area = Rect::new(*x, *y, *width, *height);
            background(ctx, area, *radii, *tile, *repeat, fill, family, images, (top, bottom), fade)
        }
        DisplayItem::Shadow { x, y, width, height, radii, offset, blur, spread, color: c, inset } => {
            let reach = blur + spread.abs() + offset.1.abs();
            if !visible(y - reach, height + 2.0 * reach) {
                return Ok(());
            }
            shadow(ctx, Rect::new(*x, *y, *width, *height), *radii, *offset, (*blur, *spread), color(*c), *inset)
        }
        DisplayItem::Unclip => ctx.restore(),
        DisplayItem::PushTransform { matrix: [a, b, c, d, e, f] } => {
            // celeris's [a, b, c, d, e, f] is x' = a*x + c*y + e, y' = b*x + d*y + f: Aurea's
            // transform with m11=a, m12=b, m21=c, m22=d, m31=e, m32=f.
            ctx.save()?;
            ctx.transform(aurea::render::Transform {
                m11: *a,
                m12: *b,
                m13: 0.0,
                m21: *c,
                m22: *d,
                m23: 0.0,
                m31: *e,
                m32: *f,
                m33: 1.0,
            })
        }
        DisplayItem::PopTransform => ctx.restore(),
        // Kept by `paint`, which knows the groups around.
        DisplayItem::PushOpacity { .. } | DisplayItem::PopOpacity => Ok(()),
        DisplayItem::Button {
            text,
            x,
            y,
            width,
            height,
        } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            let area = Area::new(*x, *y, width.max(1.0), height.max(1.0));
            draw::fill(ctx, area, BUTTON_FACE)?;
            draw::outline(ctx, area, 1.0, BUTTON_EDGE)?;
            draw::centred(ctx, text, area, small, BUTTON_INK)
        }
    }
}

thread_local! {
    /// Parsed inline SVG, by markup. Pages repeat the same icons.
    static VECTORS: std::cell::RefCell<std::collections::HashMap<std::sync::Arc<str>, Option<Picture>>> = Default::default();
}

type CanvasImages = std::collections::HashMap<usize, (std::sync::Weak<celeris::canvas::Pixels>, aurea::render::Image)>;

thread_local! {
    /// The canvases last drawn, by where their pixels are. A canvas drawn on since has others.
    static CANVASES: std::cell::RefCell<CanvasImages> = Default::default();
}

fn canvas_image(pixels: &std::sync::Arc<celeris::canvas::Pixels>) -> aurea::render::Image {
    CANVASES.with_borrow_mut(|kept| {
        let at = std::sync::Arc::as_ptr(pixels) as usize;
        if !kept.contains_key(&at) {
            kept.retain(|_, (pixels, _)| pixels.strong_count() > 0);
        }
        let image = || aurea::render::Image::new((pixels.width, pixels.height), pixels.rgba.clone());
        kept.entry(at).or_insert_with(|| (std::sync::Arc::downgrade(pixels), image())).1.clone()
    })
}

/// Runs `draw` with the parsed vector for `markup`; nothing when it does not parse.
fn with_vector(
    markup: &std::sync::Arc<str>,
    draw: impl FnOnce(&Picture) -> AureaResult<()>,
) -> AureaResult<()> {
    VECTORS.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.len() > 512 {
            cache.clear();
        }
        let entry = cache
            .entry(std::sync::Arc::clone(markup))
            .or_insert_with(|| Picture::from_markup(markup));
        match entry {
            Some(vector) => draw(vector),
            None => Ok(()),
        }
    })
}

#[cfg(test)]
mod tests {
    use crate::engine::celeris::LOAD_STACK;
    use crate::engine::celeris::media::{Backend, Media, Screen};

    /// Width of every screenshot, in pixels.
    const SHOT_WIDTH: u32 = 1280;
    /// Height of one PNG part of a long page, in pixels.
    const PART_HEIGHT: u32 = 4000;
    /// The height of the viewport-only screenshot: what a reader sees first.
    const VIEWPORT_HEIGHT: u32 = 800;

    /// A PNG of `height` pixels of `frame` from `top` down, drawn through the page painter.
    fn render_part(frame: &celeris::rendering::DisplayList, images: &crate::engine::celeris::PageImages, videos: Option<(&mut Screen, &Media)>, top: f32, height: u32) -> Vec<u8> {
        use aurea::render::{CpuRasterizer, Renderer};
        let mut raster = CpuRasterizer::with_size((SHOT_WIDTH, height));
        raster.set_blend_space(aurea::render::BlendSpace::Srgb);
        {
            let mut ctx = raster.begin_frame().unwrap();
            super::paint(ctx.as_mut(), super::Area::new(0.0, 0.0, SHOT_WIDTH as f32, height as f32), super::Area::new(0.0, 0.0, SHOT_WIDTH as f32, height as f32), frame, Some(images), videos, top, "Segoe UI").unwrap();
        }
        raster.end_frame().unwrap();
        let rgba: Vec<u8> = raster.pixels().iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8, 255]).collect();
        aurea_image::encode_png(&aurea_image::Image::new((SHOT_WIDTH, height), rgba)).expect("the part encodes as png")
    }

    /// Writes `<stem>.png` for a page that fits in one part, or `<stem>-part-NN.png` parts of
    /// [`PART_HEIGHT`] pixels for a longer one, plus `<stem>-viewport.png` of the first screen.
    fn write_shots(dir: &std::path::Path, stem: &str, frame: &celeris::rendering::DisplayList, images: &crate::engine::celeris::PageImages, page_height: f32) {
        std::fs::create_dir_all(dir).unwrap();
        let total = (page_height.ceil() as u32).max(VIEWPORT_HEIGHT);
        if total <= PART_HEIGHT {
            std::fs::write(dir.join(format!("{stem}.png")), render_part(frame, images, None, 0.0, total)).unwrap();
        } else {
            for part in 0..total.div_ceil(PART_HEIGHT) {
                let top = part * PART_HEIGHT;
                let height = (total - top).min(PART_HEIGHT);
                let png = render_part(frame, images, None, top as f32, height);
                std::fs::write(dir.join(format!("{stem}-part-{part:02}.png")), png).unwrap();
            }
        }
        std::fs::write(dir.join(format!("{stem}-viewport.png")), render_part(frame, images, None, 0.0, VIEWPORT_HEIGHT)).unwrap();
    }

    /// A file-name stem for `url`: its host and path, with anything awkward as `_`.
    fn shot_stem(url: &str) -> String {
        url.trim_start_matches("https://").trim_start_matches("http://").chars().map(|c| if c.is_ascii_alphanumeric() || "._-()".contains(c) { c } else { '_' }).collect()
    }

    /// Runs an async test body on a thread and runtime with engine-sized stacks, so
    /// script and layout do not overflow the default 2 MB test stack.
    fn on_engine_stack<Fut: std::future::Future<Output = ()>>(body: impl FnOnce() -> Fut + Send + 'static) {
        let thread = std::thread::Builder::new()
            .stack_size(LOAD_STACK)
            .spawn(move || {
                tokio::runtime::Builder::new_multi_thread()
                    .thread_stack_size(LOAD_STACK)
                    .enable_all()
                    .build()
                    .unwrap()
                    .block_on(body())
            })
            .unwrap();
        if let Err(panic) = thread.join() {
            std::panic::resume_unwind(panic);
        }
    }

    #[test]
    fn clicking_an_anchor_finds_its_link_for_block_and_inline_boxes() {
        on_engine_stack(|| async move {
        for html in [
            "<html><body><p>see <a href='/next'>go now</a> please</p></body></html>",
            "<html><body><a href='/next' style='display:block;width:200px;height:40px'>go</a></body></html>",
            "<html><body><div><a href='/next'>plain</a></div></body></html>",
            "<html><body><p><a href='/img' style='display:inline-block;width:40px;height:40px'><span style='display:inline-block;width:20px;height:20px'></span></a></p></body></html>",
            "<html><body><p><a href='/wrap'><img src='x.png' width=30 height=30></a></p></body></html>",
        ] {
            let mut browser = celeris::Browser::new(celeris::BrowserConfig {
                headless: false, debug: false, enable_javascript: true,
            }).unwrap();
            browser.set_text_measure(std::sync::Arc::new(crate::engine::celeris::AureaMeasure::new("Segoe UI")));
            browser.set_viewport_size(1280, 800);
            let (frame, _) = browser.load_html(html, "https://example.test/").await.unwrap();
            // The click path's lookup: the pointer at the anchor's centre finds its href.
            let (href, x, y, w, h) = frame.items().iter().find_map(|item| match item {
                celeris::rendering::DisplayItem::Link { href, x, y, width, height } => Some((href.clone(), *x, *y, *width, *height)),
                _ => None,
            }).unwrap_or_else(|| panic!("no link in {html}"));
            assert_eq!(super::link_at(&frame, (x + w / 2.0, y + h / 2.0)), Some(href.as_str()), "{html}");
        }
        });
    }

    /// A page with a rotated red box and a scaled blue box with text in it.
    const TRANSFORM_PAGE: &str = "<html><body style='margin:0;background:#ffffff'>        <div style='position:absolute;left:100px;top:100px;width:200px;height:20px;background:#ff0000;transform:rotate(90deg)'></div>        <div style='position:absolute;left:20px;top:200px;width:80px;height:40px;background:#0000ff;transform:scale(1.5)'>        <p style='margin:0;font:14px sans-serif'>scaled text</p></div></body></html>";

    /// Transformed boxes paint where their transforms put them: the rotated box stands up, the
    /// scaled one grows past its layout box.
    #[test]
    fn a_rotated_box_paints_rotated_and_a_scaled_one_grows() {
        on_engine_stack(|| async move {
            use aurea::render::{CpuRasterizer, Renderer};
            let mut browser = celeris::Browser::new(celeris::BrowserConfig { headless: true, debug: false, enable_javascript: true }).unwrap();
            browser.set_viewport_size(400, 300);
            let (list, _) = browser.load_html(TRANSFORM_PAGE, "https://example.test/").await.unwrap();
            let mut raster = CpuRasterizer::with_size((400, 300));
            raster.set_blend_space(aurea::render::BlendSpace::Srgb);
            {
                let mut ctx = raster.begin_frame().unwrap();
                super::paint(ctx.as_mut(), super::Area::new(0.0, 0.0, 400.0, 300.0), super::Area::new(0.0, 0.0, 400.0, 300.0), &list, None, None, 0.0, "Segoe UI").unwrap();
            }
            raster.end_frame().unwrap();
            let at = |x: usize, y: usize| raster.pixels()[y * 400 + x];
            let red = |p: u32| (p >> 16) & 0xFF > 200 && (p >> 8) & 0xFF < 60 && p & 0xFF < 60;
            let blue = |p: u32| p & 0xFF > 200 && (p >> 16) & 0xFF < 60 && (p >> 8) & 0xFF < 60;
            // The 200x20 box centred at (200, 110) stands up: it covers x 190..210 down to y 210.
            assert!(red(at(200, 200)), "the rotated box is vertical");
            assert!(!red(at(300, 110)), "the rotated box is no longer horizontal");
            // The 80x40 box at (20, 200) scales by 1.5 about its centre (60, 220): x now reaches 120.
            assert!(blue(at(110, 240)), "the scaled box grew past its layout width");
            if let Ok(path) = std::env::var("RUNE_TRANSFORM_SHOT") {
                let png = render_part(&list, &crate::engine::celeris::PageImages::new(), None, 0.0, 300);
                std::fs::write(path, png).unwrap();
            }
        });
    }

    /// Screenshots one URL: `RUNE_SHOT_URL=<url> RUNE_SHOT_OUT=<path.png> cargo test --release -- --ignored shot_url`.
    /// Writes the page (in parts when long), the first screen as `<stem>-viewport.png`, and the
    /// page's console output next to them as `<path>.console.txt`.
    #[test]
    #[ignore = "Set RUNE_SHOT_URL and RUNE_SHOT_OUT; see docs/rune/README.md"]
    fn shot_url() {
        on_engine_stack(|| async move {
            use std::io::Write;
            let url = std::env::var("RUNE_SHOT_URL").expect("RUNE_SHOT_URL");
            let out = std::path::PathBuf::from(std::env::var("RUNE_SHOT_OUT").expect("RUNE_SHOT_OUT"));
            let _ = rustls::crypto::ring::default_provider().install_default();
            let mut browser = celeris::Browser::new(celeris::BrowserConfig { headless: false, debug: false, enable_javascript: true }).unwrap();
            let (tx, rx) = std::sync::mpsc::channel();
            browser.set_console_log_sender(tx);
            browser.set_text_measure(std::sync::Arc::new(crate::engine::celeris::AureaMeasure::new("Segoe UI")));
            browser.set_viewport_size(1280, 800);
            let media = std::sync::Arc::new(Media::default());
            browser.set_media_backend(std::sync::Arc::new(Backend(std::sync::Arc::clone(&media))));
            browser.set_canvas_backend(std::sync::Arc::new(crate::engine::celeris::canvas::Backend("Segoe UI")));
            browser.set_user_active();
            // How many seconds to play the page's video for, once it is there.
            let play = std::env::var("RUNE_SHOT_PLAY").ok().and_then(|n| n.parse().ok()).unwrap_or(0.0f32);
            let mut screen = Screen::default();
            browser.set_language(crate::engine::celeris::page_language());
            if let Some(level) = std::env::var("RUNE_SHOT_LOG").ok().and_then(|level| level.parse().ok()) {
                let _ = celeris::logger::init(level);
            } else if std::env::var_os("CELERIS_PROFILE").is_some() {
                let _ = celeris::logger::init(log::LevelFilter::Info);
            }
            let started = std::time::Instant::now();
            let phase = |name: &str| eprintln!("shot: {name} done at {:.1} s", started.elapsed().as_secs_f32());
            crate::test_alloc::start_profile();
            // As the window does it: in steps, going where the page asks to go.
            let mut loading = Some(browser.begin_url(&url).await.unwrap());
            phase("shown");
            // Links to click one after another once the page is there, by a part of their address;
            // `js:...` runs a script instead.
            let walk = std::env::var("RUNE_SHOT_WALK").unwrap_or_default();
            let mut walk = walk.split('|').filter(|part| !part.is_empty());
            let mut step = 0;
            loop {
            let started = std::time::Instant::now();
            let mut loaded = std::time::Instant::now();
            while started.elapsed().as_secs() < 25 && (loading.is_some() || loaded.elapsed().as_millis() < 2400) {
                if let Some(rest) = loading.as_mut()
                    && tokio::time::timeout(std::time::Duration::from_millis(16), rest.ready()).await.is_ok()
                    && browser.load_step(rest).await.is_none()
                {
                    loading = None;
                    loaded = std::time::Instant::now();
                    phase("load");
                }
                // As the app does: a page that changed is painted, which also moves its animations on.
                if browser.pump() {
                    let _ = browser.reflow();
                }
                let next = browser.take_page_requests().into_iter().find_map(|request| match request {
                    celeris::PageRequest::Navigate { url, .. } => Some((url, None)),
                    celeris::PageRequest::Submit { url, post, .. } => Some((url, Some(post))),
                    _ => None,
                });
                if let Some((next, post)) = next {
                    phase(&format!("way to {}", next.chars().take(90).collect::<String>()));
                    loading = Some(browser.begin_from(&next, post.as_ref()).await.unwrap());
                }
                if loading.is_none() {
                    std::thread::sleep(std::time::Duration::from_millis(16));
                }
            }
            phase("pump");
            // The scripts pumped above changed the page after the load frame was made.
            browser.load_fonts().await;
            phase("fonts");
            browser.load_images().await;
            phase("images");
            // How long the finished page takes to lay out again, as after a key press.
            for _ in 0..std::env::var("RUNE_SHOT_RELAYOUTS").ok().and_then(|n| n.parse().ok()).unwrap_or(0u32) {
                browser.set_zoom(1.0);
                let began = std::time::Instant::now();
                let _ = browser.reflow();
                eprintln!("relayout {:.1} ms", began.elapsed().as_secs_f32() * 1000.0);
            }
            let frame = browser.reflow().unwrap();
            phase("layout");
            crate::test_alloc::write_profile();
            let mut images = crate::engine::celeris::decode_images(&frame, &Default::default());
            let height = frame.height();
            let dir = out.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| std::path::PathBuf::from("."));
            let mut stem = out.file_stem().and_then(|s| s.to_str()).unwrap_or("shot").to_string();
            if step > 0 {
                stem.push_str(&format!("-{step}"));
            }
            write_shots(&dir, &stem, &frame, &images, height);
            std::fs::write(out.with_extension("dom.html"), browser.document_html().unwrap_or_default()).unwrap();
            let playing = std::time::Instant::now();
            let mut seconds = 0;
            while playing.elapsed().as_secs_f32() < play {
                browser.pump();
                let frame = browser.reflow().unwrap();
                let mut raster = aurea::render::CpuRasterizer::with_size((8, 8));
                {
                    let mut ctx = aurea::render::Renderer::begin_frame(&mut raster).unwrap();
                    screen.run_hidden(ctx.as_mut(), &media, (0.0, 0.0)).unwrap();
                }
                let shot = render_part(&frame, &images, Some((&mut screen, &media)), 0.0, VIEWPORT_HEIGHT);
                if playing.elapsed().as_secs() >= seconds {
                    browser.load_images().await;
                    let fresh = crate::engine::celeris::decode_images(&frame, &images);
                    images.extend(fresh);
                    std::fs::write(dir.join(format!("{stem}-play{seconds}.png")), shot).unwrap();
                    eprintln!("shot: playing, {} items, players {:?}", frame.items().len(), media.report());
                    seconds += 2;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            // A script to put to the finished page; its answers are in the console output.
            if let Some(script) = std::env::var("RUNE_SHOT_ASK").ok().and_then(|path| std::fs::read_to_string(path).ok()) {
                let _ = browser.evaluate_script(&script, "shot question");
                browser.pump();
            }
            let Some(part) = walk.next() else { break };
            step += 1;
            // `js:` and a script does by hand what is no click on a link.
            if let Some(script) = part.strip_prefix("js:") {
                let _ = browser.evaluate_script(script, "shot step");
                phase("script");
                loaded = std::time::Instant::now();
                continue;
            }
            let place = frame.items().iter().find_map(|item| match item {
                celeris::rendering::DisplayItem::Link { href, x, y, width, height } if href.contains(part) => Some((x + width / 2.0, y + height / 2.0)),
                _ => None,
            });
            let Some((x, y)) = place else {
                eprintln!("shot: no link to {part}");
                break;
            };
            browser.pointer_move(x, y);
            browser.pointer_down(x, y);
            let clicked = browser.pointer_up(x, y);
            // A followed link is among the page's requests, taken above.
            phase(&format!("click on {part}, prevented {}, going to {:?},", clicked.default_prevented, clicked.navigate));
            loaded = std::time::Instant::now();
            }
            let mut console = std::fs::File::create(out.with_extension("console.txt")).unwrap();
            for (level, message) in rx.try_iter() {
                writeln!(console, "{level}: {message}").unwrap();
            }
        });
    }

    /// Project-specific capture hook; the shared runner converts and reviews
    /// artifacts. A passing capture is not a site compatibility assertion.
    #[test]
    #[ignore = "Requires an explicit live URL and artifact directory"]
    fn capture_live_page_for_audit() {
        on_engine_stack(|| async move {
        use std::io::Write;
        use aurea::render::{CpuRasterizer, Renderer};
        let _ = rustls::crypto::ring::default_provider().install_default();
        let url = std::env::var("RUNE_AUDIT_URL").expect("RUNE_AUDIT_URL");
        let level = if std::env::var("RUNE_AUDIT_LOG").is_ok_and(|l| l == "info") { log::LevelFilter::Debug } else { log::LevelFilter::Warn };
        let _ = celeris::logger::init(level);
        let output = std::path::PathBuf::from(std::env::var("RUNE_AUDIT_DIR").expect("RUNE_AUDIT_DIR"));
        std::fs::create_dir_all(&output).unwrap();
        let mut browser = celeris::Browser::new(celeris::BrowserConfig {
            headless: false, debug: false, enable_javascript: true,
        }).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        browser.set_console_log_sender(tx);
        browser.set_text_measure(std::sync::Arc::new(crate::engine::celeris::AureaMeasure::new("Segoe UI")));
        browser.set_viewport_size(1280, 800);
        let (mut frame, mut content) = browser.load_url(&url).await.unwrap();
        // Follow navigations the page's scripts ask for (challenges, redirects).
        let mut followed = String::new();
        for _ in 0..3 {
            let next = browser.take_page_requests().into_iter().find_map(|request| match request {
                celeris::PageRequest::Navigate { url, .. } => Some(url),
                _ => None,
            });
            let Some(next) = next else { break };
            followed.push_str(&next);
            followed.push('\n');
            (frame, content) = browser.load_url(&next).await.unwrap();
        }
        // Timers and task queues the page starts after load (IndexedDB, timers) run
        // while the live page would pump them.
        for _ in 0..150 {
            browser.pump();
            std::thread::sleep(std::time::Duration::from_millis(16));
        }
        std::fs::write(output.join("followed.txt"), followed).unwrap();
        let fonts = browser.load_fonts().await;
        let frame = if browser.load_images().await | fonts { browser.reflow().unwrap_or(frame) } else { frame };
        let images = crate::engine::celeris::decode_images(&frame, &Default::default());
        std::fs::write(output.join("content.txt"), content).unwrap();
        std::fs::write(output.join("dom.html"), browser.document_html().unwrap_or_default()).unwrap();
        let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
        let mut items = std::fs::File::create(output.join("items.tsv")).unwrap();
        for item in frame.items() {
            match item {
                DisplayItem::Text {content, x, y, style, ..} => writeln!(items, "text\t{x}\t{y}\t{}\t{}", style.size, clean(content)).unwrap(),
                DisplayItem::Link {href, x, y, width, height} => writeln!(items, "link\t{x}\t{y}\t{width}\t{height}\t{}", clean(href)).unwrap(),
                DisplayItem::Image {url, ..} => writeln!(items, "image\t{}", clean(url)).unwrap(),
                DisplayItem::Button {text, ..} => writeln!(items, "button\t{}", clean(text)).unwrap(),
                _ => (),
            }
        }
        let height = frame.height();
        std::fs::write(output.join("summary.txt"), format!("url={url}\ntitle={}\nheight={height}\nitems={}\n", browser.title().unwrap_or(""), frame.items().len())).unwrap();
        std::fs::write(output.join("console.txt"), rx.try_iter().map(|(level, message)| format!("{level}: {message}\n")).collect::<String>()).unwrap();
        for (name, scroll) in [("top", 0.0), ("middle", (height * 0.5 - 400.0).max(0.0)), ("bottom", (height - 800.0).max(0.0))] {
            let mut raster = CpuRasterizer::with_size((1280, 800));
            raster.set_blend_space(aurea::render::BlendSpace::Srgb);
            {
                let mut ctx = raster.begin_frame().unwrap();
                super::paint(ctx.as_mut(), super::Area::new(0.0, 0.0, 1280.0, 800.0), super::Area::new(0.0, 0.0, 1280.0, 800.0), &frame, Some(&images), None, scroll, "Segoe UI").unwrap();
            }
            raster.end_frame().unwrap();
            let mut bytes = b"P6\n1280 800\n255\n".to_vec();
            for pixel in raster.pixels() { bytes.extend_from_slice(&[(pixel >> 16) as u8, (pixel >> 8) as u8, *pixel as u8]); }
            std::fs::write(output.join(format!("{name}.ppm")), bytes).unwrap();
        }
        // The page as PNG parts through the same painter, offscreen, and the first screen on its own.
        let shots = std::path::PathBuf::from(std::env::var("RUNE_AUDIT_SHOTS").unwrap_or_else(|_| "D:/tmp/shots".into()));
        write_shots(&shots, &shot_stem(&url), &frame, &images, height);
        if let Ok(wanted) = std::env::var("RUNE_AUDIT_FOLLOW") {
            let (href, point) = frame.items().iter().find_map(|item| match item {
                DisplayItem::Link {href,x,y,width,height} if href.contains(&wanted) => Some((href.clone(),(*x+width/2.0,*y+height/2.0))),
                _=>None,
            }).expect("requested visible link must have a hit rectangle");
            assert_eq!(super::link_at(&frame,point),Some(href.as_str()));
            let target=crate::browser::navigation::resolve_link(&url,&href).expect("link URL resolves");
            let (next,content)=browser.load_url(&target).await.unwrap();
            assert!(!next.items().is_empty());
            std::fs::write(output.join("follow-content.txt"),content).unwrap();
            std::fs::write(output.join("follow.txt"),format!("url={target}\ntitle={}\nitems={}\n",browser.title().unwrap_or(""),next.items().len())).unwrap();
        }
        });
    }

    use super::*;
    use aurea::render::{CpuRasterizer, Renderer};
    use std::sync::Arc;

    #[test]
    fn styled_page_raster_stays_clipped_when_scrolled_and_reflowed() {
        on_engine_stack(|| async move {
        let mut browser = celeris::Browser::new(celeris::BrowserConfig {
            headless: true,
            debug: false,
            enable_javascript: true,
        })
        .unwrap();
        let family = if cfg!(target_os = "windows") {
            "Segoe UI"
        } else {
            "DejaVu Sans"
        };
        browser.set_text_measure(Arc::new(crate::engine::celeris::AureaMeasure::new(family)));
        browser.set_viewport_size(200, 128);
        let (first, _) = browser.load_html(
            "<html><body><p id='target'></p><script>var target = document.getElementById('target'); target.setAttribute('style', 'font-size:48px;line-height:1.5;color:red;font-weight:500'); target.insertAdjacentText('beforeend', 'Large text \u{d55c}\u{ad6d}\u{c5b4}');</script></body></html>",
            "https://fixture.invalid/",
        ).await.unwrap();
        assert!(first.height() >= 72.0);
        let style = first.items().iter().find_map(|item| match item {
            DisplayItem::Text { style, .. } => Some(style), _ => None,
        }).unwrap();
        assert_eq!(crate::engine::celeris::page_font(style, family).weight.number(), 500);
        let mut raster = CpuRasterizer::with_size((400, 200));
        raster.set_blend_space(aurea::render::BlendSpace::Srgb);
        for (width, frame) in [
            (200.0, first),
            (300.0, {
                browser.set_viewport_size(300, 128);
                browser.reflow().unwrap()
            }),
        ] {
            let area = Area::new(40.0, 32.0, width, 128.0);
            {
                let mut ctx = raster.begin_frame().unwrap();
                ctx.clear(Color::rgb(17, 23, 31)).unwrap();
                paint(ctx.as_mut(), area, area, &frame, None, None, 16.0, family).unwrap();
            }
            raster.end_frame().unwrap();
            let mut ink_top = 200;
            let mut ink_bottom = 0;
            for (index, pixel) in raster.pixels().iter().copied().enumerate() {
                let x = index % 400;
                let y = index / 400;
                if !area.contains((x as f32, y as f32)) {
                    assert_eq!(pixel, 0xff11_171f, "page escaped clip at {x},{y}");
                } else {
                    let (r, g, b) = ((pixel >> 16) & 255, (pixel >> 8) & 255, pixel & 255);
                    if r > 100 && g < 150 && b < 150 && y < 90 {
                        ink_top = ink_top.min(y);
                        ink_bottom = ink_bottom.max(y);
                    }
                }
            }
            assert!(
                ink_bottom > ink_top + 24,
                "large CSS text must reach the native painter"
            );
        }
        });
    }
}
