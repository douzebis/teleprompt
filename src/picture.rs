// SPDX-FileCopyrightText: 2026 Frederic Ruget <fred@atlant.is> (GitHub: @douzebis)
//
// SPDX-License-Identifier: MIT

//! Images on the terminal (docs/specs/0001-teleprompt.md S8, S9, D3): the
//! splash and `--doctor`'s test image. Decoded by `image` (PNG, JPEG,
//! GIF's first frame) or, with the `svg` feature, rendered by `resvg`;
//! shown at the terminal's width, at most half its height, centered,
//! with the protocol S9 chose: kitty, iTerm2, sixel, or Unicode
//! half-blocks.

use std::path::Path;

use image::RgbaImage;

use crate::cli::Graphics;

/// The width an SVG is rendered at, in pixels, before it is fitted.
const SVG_WIDTH: u32 = 1200;

/// Loads an image file.
pub fn load(path: &Path) -> Result<RgbaImage, String> {
    let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
    let is_svg = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("svg"));
    if is_svg {
        return load_svg(&bytes);
    }
    let image = image::ImageReader::new(std::io::Cursor::new(&bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    Ok(image.to_rgba8())
}

#[cfg(feature = "svg")]
fn load_svg(bytes: &[u8]) -> Result<RgbaImage, String> {
    use resvg::{tiny_skia, usvg};
    let mut options = usvg::Options::default();
    // Text in an SVG takes the fonts installed here (D3: the README says
    // so).
    std::sync::Arc::make_mut(&mut options.fontdb).load_system_fonts();
    let tree = usvg::Tree::from_data(bytes, &options).map_err(|e| e.to_string())?;
    let size = tree.size();
    let scale = SVG_WIDTH as f32 / size.width().max(1.0);
    let (w, h) = (SVG_WIDTH, ((size.height() * scale).ceil() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("an empty SVG")?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    RgbaImage::from_raw(w, h, pixmap.take_demultiplied()).ok_or_else(|| "an SVG of no size".into())
}

#[cfg(not(feature = "svg"))]
fn load_svg(_bytes: &[u8]) -> Result<RgbaImage, String> {
    Err("SVG isn't supported by this build (the svg feature is off)".into())
}

/// The cells an image takes (columns, rows): the terminal's width, at most
/// half its height, its proportions kept, a cell being `cell` pixels
/// (height, width) when known, else twice as tall as wide.
pub fn fit(image: (u32, u32), screen: (u16, u16), cell: Option<(u16, u16)>) -> (u16, u16) {
    let (w, h) = (image.0.max(1) as f64, image.1.max(1) as f64);
    let (cell_h, cell_w) = cell.map_or((2.0, 1.0), |(ch, cw)| (ch.max(1) as f64, cw.max(1) as f64));
    // Rows per column for this image: its height in cells over its width.
    let ratio = (h / w) * (cell_w / cell_h);
    let max_cols = screen.1.max(1) as f64;
    let max_rows = (screen.0 / 2).max(1) as f64;
    let mut cols = max_cols;
    let mut rows = (cols * ratio).round();
    if rows > max_rows {
        rows = max_rows;
        cols = (rows / ratio).round().min(max_cols);
    }
    (cols.max(1.0) as u16, rows.max(1.0) as u16)
}

/// Base64, standard alphabet, padded.
pub fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (chunk[0] as u32) << 16
            | (*chunk.get(1).unwrap_or(&0) as u32) << 8
            | *chunk.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * k) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// How to show an image.
#[derive(Debug, Clone, Copy)]
pub struct Target {
    pub graphics: Graphics,
    /// The terminal's size (rows, columns).
    pub screen: (u16, u16),
    /// A cell's size in pixels (height, width), if known.
    pub cell: Option<(u16, u16)>,
    /// 24-bit colors for half-blocks, else the 256-color palette.
    pub truecolor: bool,
}

/// The bytes that show `image` (named `name` where it can't be shown),
/// from the start of a line, ending at the start of the line below it.
pub fn render(image: &RgbaImage, name: &str, target: &Target) -> Result<Vec<u8>, String> {
    let (cols, rows) = fit(image.dimensions(), target.screen, target.cell);
    let indent = (target.screen.1.saturating_sub(cols) / 2) as usize;
    let pad = if indent > 0 {
        format!("\x1b[{indent}C")
    } else {
        String::new()
    };
    let mut out = String::new();
    match target.graphics {
        Graphics::None => out.push_str(&format!("[{name}]\r\n")),
        Graphics::Kitty => {
            // RGBA, in chunks of 4096; placed in cells; no replies (q=2),
            // which would land among the keys.
            let data = base64(image.as_raw());
            let chunks: Vec<&str> = data
                .as_bytes()
                .chunks(4096)
                .map(|c| std::str::from_utf8(c).expect("base64"))
                .collect();
            out.push_str(&pad);
            for (k, chunk) in chunks.iter().enumerate() {
                let more = u8::from(k + 1 < chunks.len());
                if k == 0 {
                    let (w, h) = image.dimensions();
                    out.push_str(&format!(
                        "\x1b_Ga=T,f=32,s={w},v={h},c={cols},r={rows},q=2,m={more};{chunk}\x1b\\"
                    ));
                } else {
                    out.push_str(&format!("\x1b_Gm={more};{chunk}\x1b\\"));
                }
            }
            out.push_str("\r\n");
        }
        Graphics::Iterm => {
            let mut png = Vec::new();
            image::DynamicImage::ImageRgba8(image.clone())
                .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
                .map_err(|e| e.to_string())?;
            out.push_str(&pad);
            out.push_str(&format!(
                "\x1b]1337;File=inline=1;size={};width={cols};height={rows};preserveAspectRatio=1:{}\x07\r\n",
                png.len(),
                base64(&png)
            ));
        }
        Graphics::Sixel => {
            let (cell_h, cell_w) = target.cell.unwrap_or((20, 10));
            let (w, h) = (cols as u32 * cell_w as u32, rows as u32 * cell_h as u32);
            let resized =
                image::imageops::resize(image, w, h, image::imageops::FilterType::Triangle);
            let sixel =
                icy_sixel::SixelImage::from_rgba(resized.into_raw(), w as usize, h as usize)
                    .encode()
                    .map_err(|e| e.to_string())?;
            out.push_str(&pad);
            out.push_str(&sixel);
            out.push('\r');
        }
        Graphics::Blocks => {
            out.push_str(&half_blocks(image, cols, rows, indent, target.truecolor));
        }
    }
    Ok(out.into_bytes())
}

/// Two pixels a cell (`▀`: the top one in front, the bottom one behind);
/// a transparent pixel left to the terminal's background.
fn half_blocks(image: &RgbaImage, cols: u16, rows: u16, indent: usize, truecolor: bool) -> String {
    let resized = image::imageops::resize(
        image,
        cols as u32,
        rows as u32 * 2,
        image::imageops::FilterType::Triangle,
    );
    let color = |p: &image::Rgba<u8>, ground: u8| {
        if truecolor {
            format!("\x1b[{ground}8;2;{};{};{}m", p[0], p[1], p[2])
        } else {
            format!("\x1b[{ground}8;5;{}m", ansi256(p[0], p[1], p[2]))
        }
    };
    let mut out = String::new();
    for row in 0..rows as u32 {
        out.push_str(&" ".repeat(indent));
        for col in 0..cols as u32 {
            let top = resized.get_pixel(col, row * 2);
            let bottom = resized.get_pixel(col, row * 2 + 1);
            match (top[3] >= 128, bottom[3] >= 128) {
                (true, true) => {
                    out.push_str(&color(top, 3));
                    out.push_str(&color(bottom, 4));
                    out.push('▀');
                }
                (true, false) => {
                    out.push_str("\x1b[49m");
                    out.push_str(&color(top, 3));
                    out.push('▀');
                }
                (false, true) => {
                    out.push_str("\x1b[49m");
                    out.push_str(&color(bottom, 3));
                    out.push('▄');
                }
                (false, false) => out.push_str("\x1b[0m "),
            }
        }
        out.push_str("\x1b[0m\r\n");
    }
    out
}

/// The nearest color of the 256-color palette's cube and grays.
pub fn ansi256(r: u8, g: u8, b: u8) -> u8 {
    let level = |v: u8| {
        if v < 48 {
            0
        } else if v < 115 {
            1
        } else {
            (v - 35) / 40
        }
    };
    let (lr, lg, lb) = (level(r), level(g), level(b));
    let cube = 16 + 36 * lr + 6 * lg + lb;
    let value = |l: u8| if l == 0 { 0 } else { 55 + 40 * l as i32 };
    let cube_distance = (value(lr) - r as i32).pow(2)
        + (value(lg) - g as i32).pow(2)
        + (value(lb) - b as i32).pow(2);
    let mean = (r as i32 + g as i32 + b as i32) / 3;
    let gray_index = ((mean - 8).max(0) / 10).min(23);
    let gray = 8 + 10 * gray_index;
    let gray_distance =
        (gray - r as i32).pow(2) + (gray - g as i32).pow(2) + (gray - b as i32).pow(2);
    if gray_distance < cube_distance {
        232 + gray_index as u8
    } else {
        cube
    }
}

/// `--doctor`'s test image: a gradient of hues over a gradient of light.
pub fn test_image() -> RgbaImage {
    RgbaImage::from_fn(240, 60, |x, y| {
        let hue = x as f32 / 240.0 * 6.0;
        let light = 1.0 - y as f32 / 60.0;
        let f = hue.fract();
        let (r, g, b) = match hue as u32 {
            0 => (1.0, f, 0.0),
            1 => (1.0 - f, 1.0, 0.0),
            2 => (0.0, 1.0, f),
            3 => (0.0, 1.0 - f, 1.0),
            4 => (f, 0.0, 1.0),
            _ => (1.0, 0.0, 1.0 - f),
        };
        let c = |v: f32| (v * light * 255.0) as u8;
        image::Rgba([c(r), c(g), c(b), 255])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_is_standard() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn images_fit_the_width_and_half_the_height() {
        // A wide image: the full width, rows in proportion.
        assert_eq!(fit((800, 200), (40, 80), None), (80, 10));
        // A tall one: half the height, columns in proportion.
        assert_eq!(fit((200, 800), (40, 80), None), (10, 20));
        // Square cells (pixels known): twice the rows.
        assert_eq!(fit((800, 200), (40, 80), Some((10, 10))), (80, 20));
        assert_eq!(fit((1, 1), (1, 1), None), (1, 1));
    }

    fn target(graphics: Graphics) -> Target {
        Target {
            graphics,
            screen: (24, 80),
            cell: Some((20, 10)),
            truecolor: true,
        }
    }

    fn red(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_pixel(w, h, image::Rgba([255, 0, 0, 255]))
    }

    #[test]
    fn kitty_sends_rgba_in_chunks_placed_in_cells() {
        let out =
            String::from_utf8(render(&red(100, 100), "x.png", &target(Graphics::Kitty)).unwrap())
                .unwrap();
        // 100x100 RGBA is 40000 bytes, 53336 in base64: 14 chunks.
        assert_eq!(out.matches("\x1b_G").count(), 14);
        assert!(
            out.contains("a=T,f=32,s=100,v=100,c=24,r=12,q=2,m=1;"),
            "{}",
            &out[..80]
        );
        assert!(out.ends_with("\x1b_Gm=0;") || out.contains("\x1b_Gm=0;"));
        // Centered: (80 - 24) / 2 columns in.
        assert!(out.starts_with("\x1b[28C"));
    }

    #[test]
    fn iterm_sends_a_png() {
        let out = String::from_utf8(render(&red(4, 4), "x.png", &target(Graphics::Iterm)).unwrap())
            .unwrap();
        assert!(out.contains("\x1b]1337;File=inline=1;size="), "{out}");
        // A PNG's signature, in base64.
        assert!(out.contains(":iVBORw0KGgo"), "{out}");
    }

    #[test]
    fn sixel_is_a_dcs_sequence() {
        let out =
            String::from_utf8(render(&red(10, 10), "x.png", &target(Graphics::Sixel)).unwrap())
                .unwrap();
        assert!(out.contains("\x1bP"), "{out:?}");
        assert!(out.contains("\x1b\\"), "{out:?}");
    }

    #[test]
    fn half_blocks_draw_two_pixels_a_cell() {
        let mut t = target(Graphics::Blocks);
        t.screen = (4, 2);
        t.cell = None;
        let out = String::from_utf8(render(&red(2, 2), "x.png", &t).unwrap()).unwrap();
        assert_eq!(
            out,
            "\x1b[38;2;255;0;0m\x1b[48;2;255;0;0m▀\x1b[38;2;255;0;0m\x1b[48;2;255;0;0m▀\x1b[0m\r\n"
        );
        t.truecolor = false;
        let out = String::from_utf8(render(&red(2, 2), "x.png", &t).unwrap()).unwrap();
        assert!(out.starts_with("\x1b[38;5;196m\x1b[48;5;196m▀"), "{out:?}");
    }

    #[test]
    fn without_graphics_the_name_is_shown() {
        let out = render(&red(2, 2), "logo.png", &target(Graphics::None)).unwrap();
        assert_eq!(out, b"[logo.png]\r\n");
    }

    #[test]
    fn the_palette_is_matched() {
        assert_eq!(ansi256(255, 0, 0), 196);
        assert_eq!(ansi256(0, 0, 0), 16);
        assert_eq!(ansi256(128, 128, 128), 244);
        assert_eq!(ansi256(255, 255, 255), 231);
    }

    #[cfg(feature = "svg")]
    #[test]
    fn an_svg_is_rendered() {
        let dir = std::env::temp_dir().join(format!("teleprompt-svg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("x.svg");
        std::fs::write(&path, r#"<svg xmlns="http://www.w3.org/2000/svg" width="20" height="10"><rect width="20" height="10" fill="red"/></svg>"#).unwrap();
        let image = load(&path).unwrap();
        assert_eq!(image.dimensions(), (SVG_WIDTH, SVG_WIDTH / 2));
        assert_eq!(image.get_pixel(10, 10), &image::Rgba([255, 0, 0, 255]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
