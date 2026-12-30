//! Page icons: PNG, JPEG, GIF, WebP, SVG and the entries of ICO files, shrunk
//! to the size the tab bar draws them at, smoothly.

use crate::browser::Favicon;

/// Largest icon file read.
const MAX_BYTES: usize = 1024 * 1024;
/// Side the icon is shrunk to, when larger. Tabs draw 16 logical pixels, so
/// this is enough for a 2x display.
const SIDE: u32 = 32;
const PNG_SIGNATURE: [u8; 4] = [0x89, b'P', b'N', b'G'];

/// The icon in `data`, or `None` when it cannot be decoded. An ICO file gives
/// the entry closest to `SIDE`; SVG is drawn at `SIDE`; other formats go
/// through the image decoder.
pub fn decode(data: &[u8]) -> Option<Favicon> {
    let (width, height, rgba) = if data.starts_with(&[0, 0, 1, 0]) {
        let entry = best_entry(data)?;
        if entry.starts_with(&PNG_SIGNATURE) {
            raster(entry)?
        } else {
            dib(entry)?
        }
    } else if is_svg(data) {
        svg(data)?
    } else {
        raster(data)?
    };
    let (width, height, rgba) = shrink(width, height, rgba, SIDE);
    Favicon::new(width, height, rgba)
}

fn is_svg(data: &[u8]) -> bool {
    let head = &data[..data.len().min(512)];
    std::str::from_utf8(head).is_ok_and(|text| text.trim_start().starts_with('<') && text.contains("<svg"))
}

/// An SVG icon drawn into a transparent square of `SIDE` pixels.
fn svg(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let text = std::str::from_utf8(data.get(..data.len().min(MAX_BYTES))?).ok()?;
    let picture = super::picture::Picture::from_file(text)?;
    let side = SIDE as f32;
    let pixels = aurea::render::CpuRasterizer::offscreen((SIDE, SIDE), 1.0, |ctx| {
        picture.draw(
            ctx,
            aurea::Rect::new(0.0, 0.0, side, side),
            aurea::render::Color::rgba(0, 0, 0, 255),
            crate::ui::page_font_family(),
        )
    })
    .ok()?;
    Some((pixels.width, pixels.height, pixels.rgba))
}

fn raster(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let image = aurea::window::clipboard::ClipboardImage::decode(bytes, MAX_BYTES).ok()?;
    Some((image.width, image.height, image.rgba))
}

/// The entry of an ICO file closest to `SIDE`: the smallest one at least that
/// big, or else the largest, among PNG and bitmap entries.
fn best_entry(data: &[u8]) -> Option<&[u8]> {
    let count = usize::from(le16(data, 4)?);
    let mut best: Option<(u64, &[u8])> = None;
    for i in 0..count {
        let entry = 6 + 16 * i;
        let width = match *data.get(entry)? {
            0 => 256,
            w => u64::from(w),
        };
        let height = match *data.get(entry + 1)? {
            0 => 256,
            h => u64::from(h),
        };
        let size = le32(data, entry + 8)? as usize;
        let offset = le32(data, entry + 12)? as usize;
        let bytes = data.get(offset..offset.checked_add(size)?)?;
        let usable = bytes.starts_with(&PNG_SIGNATURE) || le32(bytes, 0) == Some(40);
        if !usable {
            continue;
        }
        let side = u64::from(SIDE);
        let area = width * height;
        // Entries at least SIDE big beat smaller ones; among those the smaller
        // wins, and among the small ones the larger.
        let score = if width >= side && height >= side { u64::MAX / 2 - area } else { area };
        if best.is_none_or(|(s, _)| score > s) {
            best = Some((score, bytes));
        }
    }
    best.map(|(_, bytes)| bytes)
}

/// A bitmap entry of an ICO file: a BITMAPINFOHEADER with pixels and an AND
/// mask, the mask's height counted twice in the header. Uncompressed 1, 4, 8,
/// 24 and 32 bits per pixel.
fn dib(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let width = le32(bytes, 4)? as usize;
    let height = (le32(bytes, 8)? as usize) / 2;
    let bpp = usize::from(le16(bytes, 14)?);
    if le32(bytes, 16)? != 0 || width == 0 || height == 0 || ![1, 4, 8, 24, 32].contains(&bpp) {
        return None;
    }
    let used = le32(bytes, 32)? as usize;
    let mut at = 40;
    let mut palette = Vec::new();
    if bpp <= 8 {
        let count = if used == 0 { 1 << bpp } else { used };
        for i in 0..count {
            let entry = bytes.get(at + 4 * i..at + 4 * i + 3)?;
            palette.push([entry[2], entry[1], entry[0]]);
        }
        at += 4 * count;
    }
    let stride = (width * bpp).div_ceil(32) * 4;
    let xor = bytes.get(at..at + stride * height)?;
    let and_stride = width.div_ceil(32) * 4;
    let and = bytes.get(at + stride * height..at + stride * height + and_stride * height);
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let row = &xor[(height - 1 - y) * stride..][..stride];
        for x in 0..width {
            let (r, g, b, mut a) = match bpp {
                32 => (row[x * 4 + 2], row[x * 4 + 1], row[x * 4], row[x * 4 + 3]),
                24 => (row[x * 3 + 2], row[x * 3 + 1], row[x * 3], 255),
                _ => {
                    let bits = bpp * x;
                    let index = usize::from(row[bits / 8] >> (8 - bpp - bits % 8)) & ((1 << bpp) - 1);
                    let [r, g, b] = *palette.get(index)?;
                    (r, g, b, 255)
                }
            };
            if let Some(and) = and {
                let mask_row = &and[(height - 1 - y) * and_stride..];
                if mask_row[x / 8] & (0x80 >> (x % 8)) != 0 && bpp != 32 {
                    a = 0;
                }
            }
            rgba.extend_from_slice(&[r, g, b, a]);
        }
    }
    Some((width as u32, height as u32, rgba))
}

fn le16(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn le32(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// The pixels averaged down (box filter, weighted by alpha) so neither side
/// exceeds `max`. Smaller images are returned as they are.
fn shrink(width: u32, height: u32, rgba: Vec<u8>, max: u32) -> (u32, u32, Vec<u8>) {
    if width == 0 || height == 0 || (width <= max && height <= max) {
        return (width, height, rgba);
    }
    let scale = f64::from(max) / f64::from(width.max(height));
    let out_w = ((f64::from(width) * scale).round() as u32).max(1);
    let out_h = ((f64::from(height) * scale).round() as u32).max(1);
    let mut out = Vec::with_capacity((out_w * out_h * 4) as usize);
    for y in 0..out_h {
        let (y0, y1) = span(y, out_h, height);
        for x in 0..out_w {
            let (x0, x1) = span(x, out_w, width);
            let (mut r, mut g, mut b, mut a, mut n) = (0u64, 0u64, 0u64, 0u64, 0u64);
            for sy in y0..y1 {
                for sx in x0..x1 {
                    let at = ((sy * width + sx) * 4) as usize;
                    let alpha = u64::from(rgba[at + 3]);
                    r += u64::from(rgba[at]) * alpha;
                    g += u64::from(rgba[at + 1]) * alpha;
                    b += u64::from(rgba[at + 2]) * alpha;
                    a += alpha;
                    n += 1;
                }
            }
            if a == 0 {
                out.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                out.extend_from_slice(&[
                    ((r + a / 2) / a) as u8,
                    ((g + a / 2) / a) as u8,
                    ((b + a / 2) / a) as u8,
                    ((a + n / 2) / n) as u8,
                ]);
            }
        }
    }
    (out_w, out_h, out)
}

/// The source pixels `[start, end)` that output pixel `i` of `out` covers.
fn span(i: u32, out: u32, src: u32) -> (u32, u32) {
    let start = (u64::from(i) * u64::from(src) / u64::from(out)) as u32;
    let end = ((u64::from(i) + 1) * u64::from(src) / u64::from(out)) as u32;
    (start.min(src - 1), end.clamp(start + 1, src))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 2x2 red PNG.
    const PNG: &[u8] = &[
        137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2, 8, 6, 0, 0, 0, 114, 182, 13, 36, 0, 0, 0, 17, 73, 68, 65, 84, 120, 156, 99, 248, 207, 192, 240, 31, 132, 25, 96, 12, 0, 71, 202, 7, 249, 103, 89, 110, 183, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
    ];

    /// An ICO file holding an unknown entry (ignored) and the PNG above.
    fn ico() -> Vec<u8> {
        let junk = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let header_len = 6 + 16 * 2;
        let png_offset = header_len + junk.len();
        let mut out = vec![0, 0, 1, 0, 2, 0];
        out.extend_from_slice(&[16, 16, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(junk.len() as u32).to_le_bytes());
        out.extend_from_slice(&(header_len as u32).to_le_bytes());
        out.extend_from_slice(&[2, 2, 0, 0, 1, 0, 32, 0]);
        out.extend_from_slice(&(PNG.len() as u32).to_le_bytes());
        out.extend_from_slice(&(png_offset as u32).to_le_bytes());
        out.extend_from_slice(&junk);
        out.extend_from_slice(PNG);
        out
    }

    #[test]
    fn png_icons_decode() {
        let icon = decode(PNG).expect("png decodes");
        assert_eq!((icon.width, icon.height), (2, 2));
    }

    #[test]
    fn ico_files_give_their_png_entry() {
        let icon = decode(&ico()).expect("ico decodes");
        assert_eq!((icon.width, icon.height), (2, 2));
    }

    #[test]
    fn svg_icons_decode_at_the_icon_size() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><rect width="16" height="16" fill="#f00"/></svg>"##;
        let icon = decode(svg).expect("svg decodes");
        assert_eq!((icon.width, icon.height), (SIDE, SIDE));
        assert_eq!(icon.rgba[3], 255);
    }

    #[test]
    fn garbage_gives_no_icon() {
        assert!(decode(b"not an icon").is_none());
        assert!(decode(&[0, 0, 1, 0, 9, 0]).is_none());
    }

    #[test]
    fn large_icons_are_shrunk_smoothly() {
        let (w, h, rgba) = shrink(64, 32, vec![7; 64 * 32 * 4], 32);
        assert_eq!((w, h), (32, 16));
        assert_eq!(rgba.len(), 32 * 16 * 4);
        // Two dark-and-light columns average to a grey, not a hard edge.
        let mut pixels = Vec::new();
        for _ in 0..2 {
            for x in 0..2 {
                pixels.extend_from_slice(if x == 0 { &[0, 0, 0, 255] } else { &[200, 200, 200, 255] });
            }
        }
        let (_, _, out) = shrink(2, 2, pixels, 1);
        assert_eq!(out, vec![100, 100, 100, 255]);
    }

    #[test]
    fn transparent_pixels_do_not_darken_their_neighbours() {
        let pixels = vec![255, 255, 255, 255, 0, 0, 0, 0];
        let (_, _, out) = shrink(2, 1, pixels, 1);
        assert_eq!(out, vec![255, 255, 255, 128]);
    }

    #[test]
    fn dark_icons_are_told_apart() {
        let black = Favicon::new(1, 1, vec![10, 10, 10, 255]).expect("icon");
        let white = Favicon::new(1, 1, vec![250, 250, 250, 255]).expect("icon");
        assert!(black.is_dark());
        assert!(!white.is_dark());
    }
}
