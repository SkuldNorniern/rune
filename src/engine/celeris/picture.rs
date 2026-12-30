//! SVG pictures as drawn: shapes through Aurea's vectors, with the texts and pictures among them.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Paint, Point, Rect, Transform, VectorImage, measure_text};
use celeris::rendering::TextStyle;
use celeris::rendering::transform::{Matrix, mul};
use celeris::svg::{self, Chunk, Fit, Label, Part, Piece};

use super::session::MAX_IMAGE_BYTES;
use super::{PageImage, page_text, svg_for_aurea};

/// How deep a picture may hold pictures.
const MAX_DEPTH: usize = 3;

pub struct Picture {
    view: [f32; 4],
    parts: Vec<Drawn>,
}

enum Drawn {
    Shapes(VectorImage),
    Text(Label),
    Image { image: PageImage, shape: Embedded },
}

struct Embedded {
    matrix: Matrix,
    /// Left, top, width and height; a side left out is the picture's own.
    place: [f32; 2],
    size: [Option<f32>; 2],
    opacity: f32,
    fit: Fit,
}

impl Picture {
    /// Reads an SVG file.
    pub fn from_file(text: &str) -> Option<Self> {
        Self::read(text, true, 0, &mut { MAX_IMAGE_BYTES })
    }

    /// Reads the markup of an inline `<svg>`.
    pub fn from_markup(markup: &str) -> Option<Self> {
        Self::read(markup, false, 0, &mut { MAX_IMAGE_BYTES })
    }

    /// `room` is how many bytes of pixels the pictures inside may still take.
    pub(super) fn read(text: &str, file: bool, depth: usize, room: &mut usize) -> Option<Self> {
        let plain = if file { !svg::needs_reading(text) } else { !text.contains("<text") && !text.contains("<image") };
        // What Aurea cannot read as it is, such as most colour names, it can once it is taken apart.
        if plain && let Ok(shapes) = VectorImage::parse_approximate(&svg_for_aurea(text)) {
            return Some(shapes.into());
        }
        let picture = if file { svg::read_file(text) } else { svg::read_markup(text) }?;
        let parts = picture.parts.into_iter().filter_map(|part| Drawn::new(part, depth, room)).collect();
        Some(Self { view: picture.view, parts })
    }

    /// Draws the picture in the middle of `dest`, as large as fits.
    pub fn draw(&self, ctx: &mut dyn DrawingContext, dest: Rect, color: Color, family: &str) -> AureaResult<()> {
        let [x, y, w, h] = self.view;
        if let [Drawn::Shapes(shapes)] = self.parts.as_slice() {
            return shapes.draw(ctx, dest, color);
        }
        let scale = (dest.width / w).min(dest.height / h);
        let matrix = [scale, 0.0, 0.0, scale, dest.x + (dest.width - w * scale) / 2.0 - x * scale, dest.y + (dest.height - h * scale) / 2.0 - y * scale];
        if !matrix.iter().all(|n| n.is_finite()) || scale <= 0.0 {
            return Ok(());
        }
        for part in &self.parts {
            match part {
                Drawn::Shapes(shapes) => shapes.draw(ctx, dest, color)?,
                Drawn::Text(label) => draw_label(ctx, label, mul(matrix, label.matrix), color, family)?,
                Drawn::Image { image, shape } => shape.draw(ctx, image, mul(matrix, shape.matrix), color, family)?,
            }
        }
        Ok(())
    }
}

impl From<VectorImage> for Picture {
    fn from(shapes: VectorImage) -> Self {
        Self { view: [0.0, 0.0, 1.0, 1.0], parts: vec![Drawn::Shapes(shapes)] }
    }
}

impl Drawn {
    fn new(part: Part, depth: usize, room: &mut usize) -> Option<Self> {
        match part {
            Part::Shapes(markup) => VectorImage::parse_approximate(&markup).ok().map(Self::Shapes),
            Part::Text(label) => Some(Self::Text(label)),
            Part::Image(image) => {
                let decoded = (depth < MAX_DEPTH).then(|| PageImage::decode_inside(&image.data, depth + 1, room)).flatten()?;
                let shape = Embedded { matrix: image.matrix, place: [image.x, image.y], size: [image.width, image.height], opacity: image.opacity, fit: image.fit };
                Some(Self::Image { image: decoded, shape })
            }
        }
    }
}

/// How much larger a matrix makes things, and what is left of it without that.
fn split_scale([a, b, c, d, e, f]: Matrix) -> Option<(f32, Matrix)> {
    let scale = (a * d - b * c).abs().sqrt();
    (scale > 0.0 && scale.is_finite()).then(|| (scale, [a / scale, b / scale, c / scale, d / scale, e, f]))
}

/// Runs `draw` under `matrix`; a mere move is given to it to add itself, so glyphs stay sharp.
fn placed(ctx: &mut dyn DrawingContext, matrix: Matrix, draw: impl FnOnce(&mut dyn DrawingContext, (f32, f32)) -> AureaResult<()>) -> AureaResult<()> {
    let [a, b, c, d, e, f] = matrix;
    let level = (a - 1.0).abs() < 1e-3 && (d - 1.0).abs() < 1e-3 && b.abs() < 1e-3 && c.abs() < 1e-3;
    if level {
        return draw(ctx, (e, f));
    }
    ctx.save()?;
    let transform = Transform { m11: a, m12: b, m21: c, m22: d, m31: e, m32: f, ..Transform::identity() };
    let drawn = ctx.transform(transform).and_then(|()| draw(ctx, (0.0, 0.0)));
    ctx.restore()?;
    drawn
}

fn draw_label(ctx: &mut dyn DrawingContext, label: &Label, matrix: Matrix, color: Color, family: &str) -> AureaResult<()> {
    let Some((scale, rest)) = split_scale(matrix) else { return Ok(()) };
    placed(ctx, rest, |ctx, (left, top)| {
        label.chunks.iter().try_for_each(|chunk| {
            let line = Line { left, top, scale, color, family };
            line.draw(ctx, chunk)
        })
    })
}

/// Where and how large a chunk of words is drawn.
struct Line<'a> {
    left: f32,
    top: f32,
    scale: f32,
    color: Color,
    family: &'a str,
}

impl Line<'_> {
    fn draw(&self, ctx: &mut dyn DrawingContext, chunk: &Chunk) -> AureaResult<()> {
        let mut laid = Vec::with_capacity(chunk.pieces.len());
        let mut width = 0.0;
        for piece in &chunk.pieces {
            let mut style = piece.style.clone();
            style.size *= self.scale;
            style.tracking *= self.scale;
            // Words too small to be read, or too large to be anything but a mistake.
            if !(0.5..4096.0).contains(&style.size) {
                return Ok(());
            }
            let took = self.fit(piece, &mut style)?;
            width += took + piece.dx * self.scale;
            laid.push((piece, style, took));
        }
        let mut x = self.left + chunk.x * self.scale - width * chunk.anchor;
        let mut y = self.top + chunk.y * self.scale;
        for (piece, style, took) in laid {
            x += piece.dx * self.scale;
            y += piece.dy * self.scale;
            self.words(ctx, piece, &style, Point::new(x, y + piece.drop * self.scale))?;
            x += took;
        }
        Ok(())
    }

    /// The width of a piece, whose letters are spread when it has to have another.
    fn fit(&self, piece: &Piece, style: &mut TextStyle) -> AureaResult<f32> {
        let mut natural = 0.0;
        page_text(&piece.text, style, self.family, |part, font, _| {
            natural += measure_text(part, font)?.width;
            AureaResult::Ok(())
        })?;
        let letters = piece.text.chars().count() as f32;
        let Some(width) = piece.width.map(|width| width * self.scale) else { return Ok(natural + style.tracking * letters) };
        if letters > 1.0 {
            style.tracking = (width - natural) / (letters - 1.0);
        }
        Ok(width)
    }

    fn words(&self, ctx: &mut dyn DrawingContext, piece: &Piece, style: &TextStyle, at: Point) -> AureaResult<()> {
        let color = piece.color.map_or(self.color, |[r, g, b]| Color::rgb(r, g, b));
        let color = Color::rgba(color.r, color.g, color.b, (f32::from(color.a) * piece.opacity).round() as u8);
        if color.a == 0 {
            return Ok(());
        }
        let paint = Paint::new().color(color);
        let mut x = at.x;
        page_text(&piece.text, style, self.family, |part, font, more| {
            let place = Point::new(x, at.y);
            if more {
                x += measure_text(part, font)?.width + style.tracking * part.chars().count() as f32;
            }
            if style.tracking == 0.0 { ctx.draw_text_with_font(part, place, font, &paint) } else { ctx.draw_text_tracked(part, place, font, &paint, None, style.tracking) }
        })
    }
}

impl Embedded {
    fn draw(&self, ctx: &mut dyn DrawingContext, image: &PageImage, matrix: Matrix, color: Color, family: &str) -> AureaResult<()> {
        let natural = match image {
            PageImage::Raster(image) => [image.width as f32, image.height as f32],
            PageImage::Vector(picture) => [picture.view[2], picture.view[3]],
            PageImage::Broken => return Ok(()),
        };
        let Some((scale, rest)) = split_scale(matrix).filter(|_| natural[0] > 0.0 && natural[1] > 0.0) else { return Ok(()) };
        // One side follows the other by the shape of the picture.
        let [w, h] = match self.size {
            [Some(w), Some(h)] => [w, h],
            [Some(w), None] => [w, w * natural[1] / natural[0]],
            [None, Some(h)] => [h * natural[0] / natural[1], h],
            [None, None] => natural,
        };
        if w <= 0.0 || h <= 0.0 {
            return Ok(());
        }
        ctx.save()?;
        let drawn = placed(ctx, rest, |ctx, (left, top)| {
            let area = Rect::new(left + self.place[0] * scale, top + self.place[1] * scale, w * scale, h * scale);
            if self.opacity < 1.0 {
                ctx.set_alpha(self.opacity)?;
            }
            match image {
                PageImage::Raster(image) => {
                    if self.fit == Fit::Cover {
                        ctx.clip_rect(area)?;
                    }
                    ctx.draw_image_rect(image, fitted(area, natural, self.fit))
                }
                PageImage::Vector(picture) => picture.draw(ctx, area, color, family),
                PageImage::Broken => Ok(()),
            }
        });
        ctx.restore()?;
        drawn
    }
}

/// The part of `area` that a picture of size `natural` takes, about its middle.
fn fitted(area: Rect, [w, h]: [f32; 2], fit: Fit) -> Rect {
    let (across, down) = (area.width / w, area.height / h);
    let scale = match fit {
        Fit::Stretch => return area,
        Fit::Inside => across.min(down),
        Fit::Cover => across.max(down),
    };
    Rect::new(area.x + (area.width - w * scale) / 2.0, area.y + (area.height - h * scale) / 2.0, w * scale, h * scale)
}

#[cfg(test)]
mod tests {
    use aurea::render::CpuRasterizer;

    use super::*;

    /// The picture drawn on white, as rows of red, green, blue and alpha.
    fn drawn(picture: &Picture, (w, h): (u32, u32)) -> Vec<u8> {
        let pixels = CpuRasterizer::offscreen((w, h), 1.0, |ctx| {
            let all = Rect::new(0.0, 0.0, w as f32, h as f32);
            ctx.draw_rect(all, &Paint::new().color(Color::rgb(255, 255, 255)))?;
            picture.draw(ctx, all, Color::rgb(0, 0, 255), "Segoe UI")
        });
        pixels.unwrap().rgba
    }

    /// The left and right ends of the pixels that `wanted` takes.
    fn across(pixels: &[u8], width: usize, wanted: impl Fn(&[u8]) -> bool) -> Option<(usize, usize)> {
        let found = pixels.chunks_exact(4).enumerate().filter(|(_, pixel)| wanted(pixel)).map(|(at, _)| at % width);
        found.fold(None, |ends, x| ends.map_or(Some((x, x)), |(from, to): (usize, usize)| Some((from.min(x), to.max(x)))))
    }

    #[test]
    fn words_are_spread_to_their_length_about_their_anchor() {
        let badge = "<svg xmlns='http://www.w3.org/2000/svg' width='200' height='40'><rect width='200' height='40' fill='#205020'/><g fill='#fff' text-anchor='middle' font-family='Verdana,sans-serif' font-size='200'><text transform='scale(.1)' x='1000' y='270' textLength='1600' font-weight='bold'>JAVA</text></g></svg>";
        let pixels = drawn(&Picture::from_file(badge).unwrap(), (200, 40));
        let (from, to) = across(&pixels, 200, |pixel| pixel[0] > 200).unwrap();
        assert!((18..=26).contains(&from) && (174..=182).contains(&to), "{from}..{to}");
    }

    #[test]
    fn pictures_inside_are_drawn_where_they_belong() {
        // A red square, 10 by 10, as an SVG file of its own.
        let svg = "<svg viewBox='0 0 40 20'><image x='20' y='0' width='20' height='20' transform='scale(.5)' href='data:image/svg+xml,%3Csvg viewBox=%220 0 10 10%22%3E%3Crect width=%2210%22 height=%2210%22 fill=%22red%22/%3E%3C/svg%3E'/><text x='30' y='15' font-size='14' fill='currentColor'>H</text></svg>";
        let pixels = drawn(&Picture::from_file(svg).unwrap(), (40, 20));
        assert_eq!(across(&pixels, 40, |pixel| pixel[0] > 250 && pixel[1] < 5), Some((10, 19)));
        assert!(across(&pixels, 40, |pixel| pixel[2] > 250 && pixel[0] < 99).is_some_and(|(from, _)| from >= 30));
    }

    #[test]
    fn colour_names_are_known() {
        let pixels = drawn(&Picture::from_file("<svg viewBox='0 0 9 9' fill='tomato'><path d='M0 0h9v9H0z'/></svg>").unwrap(), (4, 4));
        assert_eq!(&pixels[..3], [255, 99, 71]);
    }

    #[test]
    fn pictures_in_pictures_end() {
        let mut svg = "<svg viewBox='0 0 1 1'><rect width='1' height='1'/><text>x</text></svg>".to_string();
        for _ in 0..8 {
            let inner: String = svg.bytes().map(|b| format!("%{b:02x}")).collect();
            svg = format!("<svg viewBox='0 0 1 1'><image width='1' height='1' href='data:image/svg+xml,{inner}'/></svg>");
            if svg.len() > 1 << 20 {
                break;
            }
        }
        drawn(&Picture::from_file(&svg).unwrap(), (4, 4));
    }

    /// Draws the files named in `RUNE_SVGS` below one another, for looking at.
    #[test]
    #[ignore = "needs files"]
    fn svg_sheet() {
        let files: Vec<String> = std::env::var("RUNE_SVGS").unwrap().split(',').map(str::to_string).collect();
        let row = 70.0;
        let pixels = CpuRasterizer::offscreen((900, files.len() as u32 * row as u32), 1.0, |ctx| {
            ctx.draw_rect(Rect::new(0.0, 0.0, 900.0, row * files.len() as f32), &Paint::new().color(Color::rgb(255, 255, 255)))?;
            for (i, file) in files.iter().enumerate() {
                if let Some(picture) = Picture::from_file(&std::fs::read_to_string(file).unwrap()) {
                    picture.draw(ctx, Rect::new(5.0, i as f32 * row + 5.0, 890.0, row - 10.0), Color::rgb(0, 0, 0), "Segoe UI")?;
                }
            }
            Ok(())
        })
        .unwrap();
        let png = aurea_image::encode_png(&aurea_image::Image::new((pixels.width, pixels.height), pixels.rgba)).unwrap();
        std::fs::write(std::env::var("RUNE_SVG_OUT").unwrap(), png).unwrap();
    }
}
