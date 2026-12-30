//! What Celeris' canvases need from Aurea: the shapes of letters, and the pixels of pictures.

use aurea::render::{BlendSpace, Color, CpuRasterizer, PathCommand, Rect, glyph_outline, shape_text};
use celeris::canvas::{CanvasBackend, Outline, Pixels};
use celeris::rendering::TextStyle;

use super::session::MAX_IMAGE_BYTES;
use super::{PageImage, page_text};

/// The longest side an SVG file is drawn at.
const MOST_SIDE: f32 = 4096.0;

pub struct Backend(pub &'static str);

impl CanvasBackend for Backend {
    fn outline(&self, text: &str, style: &TextStyle) -> Outline {
        let mut out = Outline::default();
        let mut pen = 0.0;
        // A letter that cannot be read is left out.
        let _ = page_text(text, style, self.0, |part, font, _| {
            let shaped = shape_text(part, font)?;
            let mut last = None;
            for (at, glyph) in shaped.pen_positions() {
                if last.is_some_and(|last| last != glyph.cluster) {
                    pen += style.tracking;
                }
                last = Some(glyph.cluster);
                let (x, y) = (pen + at + glyph.offset_x, glyph.offset_y);
                if let Ok(Some(path)) = glyph_outline(glyph.face, glyph.id, shaped.size) {
                    add(&mut out, &path.commands, x, y);
                }
            }
            pen += shaped.width + if last.is_some() { style.tracking } else { 0.0 };
            aurea::AureaResult::Ok(())
        });
        out
    }

    fn decode(&self, file: &[u8]) -> Option<Pixels> {
        match PageImage::decode(file, MAX_IMAGE_BYTES)? {
            PageImage::Raster(image) => Some(Pixels { width: image.width, height: image.height, rgba: image.data.to_vec() }),
            PageImage::Vector(picture) => {
                let (width, height) = celeris::image::probe(file)?;
                let (width, height) = (width as f32, height as f32);
                let scale = (MOST_SIDE / width.max(height)).min(1.0);
                let size = ((width * scale).round().max(1.0), (height * scale).round().max(1.0));
                let drawn = CpuRasterizer::offscreen_in(BlendSpace::Srgb, (size.0 as u32, size.1 as u32), 1.0, |ctx| {
                    picture.draw(ctx, Rect::new(0.0, 0.0, size.0, size.1), Color::rgb(0, 0, 0), self.0)
                });
                drawn.ok().map(|drawn| Pixels { width: drawn.width, height: drawn.height, rgba: drawn.rgba })
            }
            PageImage::Broken => None,
        }
    }
}

fn add(out: &mut Outline, commands: &[PathCommand], x: f32, y: f32) {
    for command in commands {
        match command {
            PathCommand::MoveTo(p) => out.move_to(x + p.x, y + p.y),
            PathCommand::LineTo(p) => out.line_to(x + p.x, y + p.y),
            PathCommand::QuadTo(c, p) => out.quad_to(x + c.x, y + c.y, x + p.x, y + p.y),
            PathCommand::CubicTo(a, b, p) => out.cubic_to(x + a.x, y + a.y, x + b.x, y + b.y, x + p.x, y + p.y),
            PathCommand::Close => out.close(),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn letters_have_shapes_and_svg_files_have_pixels() {
        let style = TextStyle { families: vec!["sans-serif".to_string()].into(), size: 20.0, weight: 400, line_height: 24.0, italic: false, tracking: 0.0 };
        let far = |outline: &Outline| outline.0.iter().fold(0.0f32, |far, n| far.max(*n));
        let near = Backend("Segoe UI").outline("ll", &style);
        let wide = Backend("Segoe UI").outline("ll", &TextStyle { tracking: 10.0, ..style });
        assert!((far(&wide) - far(&near) - 10.0).abs() < 0.01, "{near:?} {wide:?}");
        let svg = b"<svg xmlns='http://www.w3.org/2000/svg' width='4' height='2'><rect width='2' height='2' fill='red'/></svg>";
        let pixels = Backend("Segoe UI").decode(svg).unwrap();
        assert_eq!((pixels.width, pixels.height, &pixels.rgba[..4], &pixels.rgba[12..16]), (4, 2, &[255, 0, 0, 255][..], &[0; 4][..]));
        assert!(Backend("Segoe UI").decode(b"none").is_none());
    }
}
