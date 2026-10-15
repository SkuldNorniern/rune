//! Paints a Celeris display list into the page area.

use aurea::AureaResult;
use aurea::render::{Color, DrawingContext, Font};
use celeris::rendering::{DisplayItem, DisplayList};

use super::draw::{self, Area, color};

const SCROLLBAR: f32 = 8.0;
const PLACEHOLDER: Color = Color::rgb(255, 247, 222);
const THUMB: Color = Color::rgb(190, 194, 200);
const LINK: Color = Color::rgb(0, 0, 238);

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

/// The bottom edge of the lowest item.
pub fn content_height(list: &DisplayList) -> f32 {
    list.items().iter().fold(0.0f32, |max, item| {
        let bottom = match item {
            DisplayItem::Text { y, style, .. } => *y + style.line_height.max(style.size),
            DisplayItem::Rectangle { y, height, .. }
            | DisplayItem::Image { y, height, .. }
            | DisplayItem::Button { y, height, .. }
            | DisplayItem::Link { y, height, .. } => *y + *height,
        };
        max.max(bottom)
    })
}

pub fn paint(
    ctx: &mut dyn DrawingContext,
    area: Area,
    list: &DisplayList,
    scroll: f32,
    family: &str,
) -> AureaResult<()> {
    draw::fill(ctx, area, color::PAGE)?;
    let small = Font::new(family, 12.0);
    let (top, bottom) = (scroll, scroll + area.h);

    ctx.save()?;
    ctx.clip_rect(area.rect())?;
    ctx.translate(area.x, area.y - scroll)?;
    let mut result = Ok(());
    for item in list.items() {
        result = item_paint(ctx, item, top, bottom, family, &small);
        if result.is_err() {
            break;
        }
    }
    ctx.restore()?;
    result?;

    let content = content_height(list);
    if content > area.h && area.h > 0.0 {
        let thumb_h = (area.h / content * area.h).max(24.0);
        let thumb_y = area.y + scroll / (content - area.h) * (area.h - thumb_h);
        let thumb = Area::new(area.right() - SCROLLBAR - 3.0, thumb_y, SCROLLBAR, thumb_h);
        draw::fill(ctx, thumb, THUMB)?;
    }
    Ok(())
}

fn item_paint(
    ctx: &mut dyn DrawingContext,
    item: &DisplayItem,
    top: f32,
    bottom: f32,
    family: &str,
    small: &Font,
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
            let font = crate::engine::celeris::page_font(style, family);
            draw::text(ctx, content, *x, *y, &font, Color::rgba(r, g, b, a))
        }
        DisplayItem::Image {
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
            let area = Area::new(*x, *y, width.max(1.0), height.max(1.0));
            draw::fill(ctx, area, PLACEHOLDER)?;
            draw::outline(ctx, area, 1.0, color::BORDER)?;
            draw::text(ctx, alt, area.x + 4.0, area.y + 4.0, small, color::DIM)
        }
        DisplayItem::Link {
            x,
            y,
            width,
            height,
            ..
        } => {
            if !visible(*y, *height) {
                return Ok(());
            }
            let underline = Area::new(*x, *y + height - 4.0, *width, 1.0);
            draw::fill(ctx, underline, LINK)
        }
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
            draw::fill(ctx, area, color::TOOLBAR)?;
            draw::outline(ctx, area, 1.0, color::BORDER)?;
            draw::centred(ctx, text, area, small, color::TEXT)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use aurea::render::{CpuRasterizer, Renderer};
    use std::sync::Arc;

    #[tokio::test]
    async fn styled_page_raster_stays_clipped_when_scrolled_and_reflowed() {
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
        assert!(content_height(&first) >= 72.0);
        let style = first.items().iter().find_map(|item| match item {
            DisplayItem::Text { style, .. } => Some(style), _ => None,
        }).unwrap();
        assert_eq!(crate::engine::celeris::page_font(style, family).weight.number(), 500);
        let mut raster = CpuRasterizer::new(400, 200);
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
                paint(ctx.as_mut(), area, &frame, 16.0, family).unwrap();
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
    }
}
