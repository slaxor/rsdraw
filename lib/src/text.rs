// SPDX-License-Identifier: GPL-3.0-only
//! Text objects as outlines in draw units: glyphs of an outline font, or
//! the bitmap system font drawn as little squares where no outline font
//! is found (font 0 is the system font in Draw).

use tiny_skia::{Path, PathBuilder};
use wimp::font::Face;

use crate::drawfile::{Bbox, FontTable, Text, Transform};
use crate::fonts::Fonts;

/// The system font's baseline, in rows from the top of its cell.
const SYSTEM_BASELINE: f32 = 12.0;

/// A laid out text object.
pub struct Shape {
    /// The glyphs, absent for empty or blank text.
    pub path: Option<Path>,
    pub bbox: Bbox,
    /// How far the text runs along its baseline, in draw units.
    pub advance: i32,
}

/// Where `text` puts its glyphs.
pub fn shape(text: &Text, fonts: &Fonts, table: Option<&FontTable>, system: &Face) -> Shape {
    let font = table
        .and_then(|t| t.name(text.font()))
        .and_then(|name| fonts.get(name));
    let face = font.as_ref().and_then(|f| f.face());
    let place = Placement::of(text);
    let mut builder = PathBuilder::new();
    let (width, ascent, descent) = match face {
        Some(face) => outline_glyphs(&face, text, &place, &mut builder),
        None => system_glyphs(system, text, &place, &mut builder),
    };
    let corners = [
        (0.0, -descent),
        (width, -descent),
        (0.0, ascent),
        (width, ascent),
    ]
    .map(|(x, y)| place.apply(x, y));
    let xs = corners.map(|(x, _)| x);
    let ys = corners.map(|(_, y)| y);
    let min = |v: [f32; 4]| v.into_iter().fold(f32::MAX, f32::min).floor() as i32;
    let max = |v: [f32; 4]| v.into_iter().fold(f32::MIN, f32::max).ceil() as i32;
    Shape {
        path: builder.finish(),
        bbox: Bbox::new(min(xs), min(ys), max(xs), max(ys)),
        advance: width.round() as i32,
    }
}

/// Maps text-local coordinates (baseline start at 0,0, draw units) to
/// the drawing: through the matrix of transformed text, then to `origin`.
struct Placement {
    m: [f32; 4],
    shift: (f32, f32),
}

impl Placement {
    fn of(text: &Text) -> Placement {
        let Transform([a, b, c, d, e, f]) = text.transform.unwrap_or(Transform::IDENTITY);
        let fixed = |v: i32| v as f32 / 65536.0;
        Placement {
            m: [fixed(a), fixed(b), fixed(c), fixed(d)],
            shift: ((text.origin.x + e) as f32, (text.origin.y + f) as f32),
        }
    }

    fn apply(&self, x: f32, y: f32) -> (f32, f32) {
        let [a, b, c, d] = self.m;
        (a * x + c * y + self.shift.0, b * x + d * y + self.shift.1)
    }
}

struct Outline<'a> {
    builder: &'a mut PathBuilder,
    place: &'a Placement,
    pen: f32,
    scale: (f32, f32),
}

impl Outline<'_> {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        self.place
            .apply(self.pen + x * self.scale.0, y * self.scale.1)
    }
}

impl ttf_parser::OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.builder.move_to(x, y);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.at(x, y);
        self.builder.line_to(x, y);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let ((x1, y1), (x, y)) = (self.at(x1, y1), self.at(x, y));
        self.builder.quad_to(x1, y1, x, y);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ((x1, y1), (x2, y2), (x, y)) = (self.at(x1, y1), self.at(x2, y2), self.at(x, y));
        self.builder.cubic_to(x1, y1, x2, y2, x, y);
    }

    fn close(&mut self) {
        self.builder.close();
    }
}

/// Returns width, ascent and descent in draw units.
fn outline_glyphs(
    face: &ttf_parser::Face,
    text: &Text,
    place: &Placement,
    builder: &mut PathBuilder,
) -> (f32, f32, f32) {
    let em = f32::from(face.units_per_em());
    let scale = (text.size.0 as f32 / em, text.size.1 as f32 / em);
    let mut outline = Outline {
        builder,
        place,
        pen: 0.0,
        scale,
    };
    for &byte in &text.text {
        let glyph = face
            .glyph_index(char::from(byte))
            .unwrap_or(ttf_parser::GlyphId(0));
        face.outline_glyph(glyph, &mut outline);
        let advance = face.glyph_hor_advance(glyph).unwrap_or(0);
        outline.pen += f32::from(advance) * scale.0;
    }
    (
        outline.pen,
        f32::from(face.ascender()) * scale.1,
        -f32::from(face.descender()) * scale.1,
    )
}

/// The system font: a cell `size.0` wide and `size.1` high per character.
fn system_glyphs(
    system: &Face,
    text: &Text,
    place: &Placement,
    builder: &mut PathBuilder,
) -> (f32, f32, f32) {
    let (cw, ch) = (text.size.0 as f32, text.size.1 as f32);
    let (px, py) = (cw / system.width as f32, ch / system.height as f32);
    let top = SYSTEM_BASELINE * py;
    for (i, &byte) in text.text.iter().enumerate() {
        let left = i as f32 * cw;
        for (row, bits) in system.glyph(char::from(byte)).iter().enumerate() {
            let y = top - row as f32 * py;
            for col in (0..system.width).filter(|c| bits >> (system.width - 1 - c) & 1 == 1) {
                let x = left + col as f32 * px;
                let corners = [(x, y), (x + px, y), (x + px, y - py), (x, y - py)];
                let [first, rest @ ..] = corners.map(|(x, y)| place.apply(x, y));
                builder.move_to(first.0, first.1);
                rest.iter().for_each(|&(x, y)| builder.line_to(x, y));
                builder.close();
            }
        }
    }
    (text.text.len() as f32 * cw, top, ch - top)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::{Colour, Point};
    use wimp::font::Font;

    fn text(s: &str, transform: Option<Transform>) -> Text {
        Text {
            high: 0,
            bbox: Bbox::default(),
            transform,
            font_flags: 0,
            colour: Colour::BLACK,
            background: Colour::WHITE,
            style: 0,
            size: (8000, 16000),
            origin: Point::new(1000, 2000),
            text: s.as_bytes().to_vec(),
        }
    }

    #[test]
    fn system_font_cells_set_the_box() {
        let font = Font::spleen();
        let cases = [
            (None, Bbox::new(1000, -2000, 25000, 14000)),
            (
                Some(Transform([0, 0x10000, -0x10000, 0, 0, 0])),
                Bbox::new(-11000, 2000, 5000, 26000),
            ),
        ];
        for (transform, want) in cases {
            let shape = shape(&text("abc", transform), &Fonts::none(), None, font.base());
            assert_eq!(shape.bbox, want, "{transform:?}");
            assert!(shape.path.is_some());
        }
    }

    #[test]
    fn blank_text_has_no_path() {
        let font = Font::spleen();
        let shape = shape(&text("  ", None), &Fonts::none(), None, font.base());
        assert!(shape.path.is_none());
        assert_eq!(shape.bbox, Bbox::new(1000, -2000, 17000, 14000));
    }
}
