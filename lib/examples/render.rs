// SPDX-License-Identifier: GPL-3.0-only
//! Renders a Draw file to a PPM image, `pixels` wide:
//! `cargo run -p drawplus --example render -- in,aff out.ppm [pixels]`

use std::error::Error;

use drawplus::drawfile;
use drawplus::fonts::Fonts;
use drawplus::render::{self, Typeface};
use tiny_skia::{Color, Pixmap, Transform};
use wimp::font::Font;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [input, output, rest @ ..] = args.as_slice() else {
        return Err("usage: render in,aff out.ppm [pixels]".into());
    };
    let width: u32 = rest.first().map_or(Ok(800), |w| w.parse())?;
    let drawing = drawfile::parse(&std::fs::read(input)?)?;
    let b = drawing.bbox;
    let k = width as f32 / (b.x1 - b.x0).max(1) as f32;
    let height = (((b.y1 - b.y0) as f32 * k).ceil() as u32).max(1);
    let mut pixmap = Pixmap::new(width, height).ok_or("image too large")?;
    pixmap.fill(Color::WHITE);
    let to_device = Transform::from_row(k, 0.0, 0.0, -k, -b.x0 as f32 * k, b.y1 as f32 * k);
    let system = Font::spleen();
    let typeface = Typeface {
        fonts: &Fonts::system(),
        system: system.base(),
        pictures: &Default::default(),
    };
    render::render(&drawing, &typeface, &mut pixmap.as_mut(), to_device, 0);
    let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
    for [r, g, b, _] in pixmap.data().as_chunks::<4>().0 {
        ppm.extend_from_slice(&[*r, *g, *b]);
    }
    std::fs::write(output, ppm)?;
    Ok(())
}
