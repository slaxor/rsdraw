// SPDX-License-Identifier: GPL-3.0-only
//! Rendering a drawing into an anti-aliased pixmap with tiny-skia.
//! Geometry stays in draw units; one transform maps it to device pixels.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

use tiny_skia::{
    Color, FillRule, FilterQuality, LineCap, LineJoin, Paint, Path as SkPath, PathBuilder, Pixmap,
    PixmapMut, PixmapPaint, Stroke, StrokeDash, Transform as SkTransform,
};
use wimp::font::Face;

use crate::drawfile::{
    Cap, Colour, Drawing, Element, FontTable, Join, Object, Opaque, Path, Point, Transform,
};
use crate::fonts::Fonts;
use crate::text;
use crate::{images, textarea};

/// Picture object types shown as a frame when they cannot be decoded:
/// sprite, transformed sprite, JPEG.
const FRAMED_KINDS: [u32; 3] = [5, 13, 16];

/// Everything needed to draw text.
pub struct Typeface<'a> {
    pub fonts: &'a Fonts,
    pub system: &'a Face,
    pub pictures: &'a Pictures,
}

/// A decoded sprite or JPEG, ready to draw.
pub struct Picture {
    pixmap: Pixmap,
    /// Draw units per pixel.
    pixel: (f64, f64),
}

/// Decoded pictures by their object data, so redraws do not decode
/// again.
#[derive(Default)]
pub struct Pictures(RefCell<HashMap<u64, Option<Rc<Picture>>>>);

impl Pictures {
    /// The picture of a sprite (5), transformed sprite (13) or JPEG (16)
    /// object, if it can be decoded.
    pub fn get(&self, kind: u32, data: &[u8]) -> Option<Rc<Picture>> {
        let mut hasher = DefaultHasher::new();
        (kind, data).hash(&mut hasher);
        self.0
            .borrow_mut()
            .entry(hasher.finish())
            .or_insert_with(|| decode(kind, data).map(Rc::new))
            .clone()
    }
}

fn decode(kind: u32, data: &[u8]) -> Option<Picture> {
    let image = match kind {
        5 => images::sprite(data)?,
        13 => images::sprite(data.get(images::TRANSFORMED_SPRITE.picture..)?)?,
        16 => images::jpeg(data)?,
        _ => return None,
    };
    let premultiplied = image
        .rgba
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|&[r, g, b, a]| {
            let m = |c: u8| (u16::from(c) * u16::from(a) / 255) as u8;
            [m(r), m(g), m(b), a]
        })
        .collect();
    let size = tiny_skia::IntSize::from_wh(image.width, image.height)?;
    Some(Picture {
        pixmap: Pixmap::from_vec(premultiplied, size)?,
        pixel: image.pixel,
    })
}

/// Draws the objects of `drawing` with `to_device` mapping draw units to
/// pixels of `pixmap`, leaving out top-level objects on the layers set in
/// `hidden_layers` (one bit per layer).
pub fn render(
    drawing: &Drawing,
    typeface: &Typeface,
    pixmap: &mut PixmapMut,
    to_device: SkTransform,
    hidden_layers: u32,
) {
    let mut r = Renderer {
        pixmap,
        to_device,
        typeface,
        table: drawing.fonts(),
    };
    drawing
        .objects
        .iter()
        .filter(|o| hidden_layers >> o.layer() & 1 == 0)
        .for_each(|o| r.object(o));
}

struct Renderer<'a, 'p> {
    pixmap: &'a mut PixmapMut<'p>,
    to_device: SkTransform,
    typeface: &'a Typeface<'a>,
    table: Option<&'a FontTable>,
}

impl Renderer<'_, '_> {
    fn object(&mut self, object: &Object) {
        match object {
            Object::Path(p) => self.path(p),
            Object::Text(t) => {
                let shape = text::shape(t, self.typeface.fonts, self.table, self.typeface.system);
                if let (Some(path), Some(paint)) = (shape.path, paint(t.colour)) {
                    self.pixmap
                        .fill_path(&path, &paint, FillRule::Winding, self.to_device, None);
                }
            }
            Object::Group(g) => g.objects.iter().for_each(|o| self.object(o)),
            Object::Tagged(t) => self.object(&t.object),
            Object::Opaque(o) if o.kind == 9 => {
                let laid = textarea::layout(&o.data, self.typeface);
                for t in &laid.lines {
                    let shape = text::shape(
                        t,
                        self.typeface.fonts,
                        Some(&laid.table),
                        self.typeface.system,
                    );
                    if let (Some(path), Some(paint)) = (shape.path, paint(t.colour)) {
                        self.pixmap.fill_path(
                            &path,
                            &paint,
                            FillRule::Winding,
                            self.to_device,
                            None,
                        );
                    }
                }
            }
            Object::Opaque(o) if self.picture(o) => {}
            Object::Opaque(o) if FRAMED_KINDS.contains(&o.kind) => {
                let b = o.bbox;
                let frame = outline(&[
                    Element::Move(Point::new(b.x0, b.y0)),
                    Element::Line(Point::new(b.x1, b.y0)),
                    Element::Line(Point::new(b.x1, b.y1)),
                    Element::Line(Point::new(b.x0, b.y1)),
                    Element::Close,
                ]);
                if let (Some(frame), Some(paint)) = (frame, paint(Colour::rgb(160, 160, 160))) {
                    let hairline = Stroke::default();
                    self.pixmap
                        .stroke_path(&frame, &paint, &hairline, self.to_device, None);
                }
            }
            Object::FontTable(_) | Object::Opaque(_) => {}
        }
    }

    /// Draws a sprite, transformed sprite or JPEG; false if it is none or
    /// cannot be decoded.
    fn picture(&mut self, o: &Opaque) -> bool {
        let Some(picture) = self.typeface.pictures.get(o.kind, &o.data) else {
            return false;
        };
        let (w, h) = (
            picture.pixmap.width() as f32,
            picture.pixmap.height() as f32,
        );
        let place = match images::layout(o.kind) {
            None => {
                let b = o.bbox;
                let (bw, bh) = ((b.x1 - b.x0) as f32, (b.y1 - b.y0) as f32);
                SkTransform::from_row(bw / w, 0.0, 0.0, -bh / h, b.x0 as f32, b.y1 as f32)
            }
            Some(layout) => {
                let Some(Transform([a, b, c, d, e, f])) = images::matrix(&o.data, layout.matrix)
                else {
                    return false;
                };
                let k = |v: i32| v as f32 / 65536.0;
                let (px, py) = (picture.pixel.0 as f32, picture.pixel.1 as f32);
                SkTransform::from_row(k(a), k(b), k(c), k(d), e as f32, f as f32)
                    .pre_concat(SkTransform::from_row(px, 0.0, 0.0, -py, 0.0, h * py))
            }
        };
        let quality = if o.kind == 16 {
            FilterQuality::Bilinear
        } else {
            FilterQuality::Nearest
        };
        let paint = PixmapPaint {
            quality,
            ..PixmapPaint::default()
        };
        self.pixmap.draw_pixmap(
            0,
            0,
            picture.pixmap.as_ref(),
            &paint,
            self.to_device.pre_concat(place),
            None,
        );
        true
    }

    fn path(&mut self, p: &Path) {
        let Some(shape) = outline(&p.elements) else {
            return;
        };
        if let Some(fill) = paint(p.fill) {
            let rule = if p.even_odd() {
                FillRule::EvenOdd
            } else {
                FillRule::Winding
            };
            self.pixmap
                .fill_path(&shape, &fill, rule, self.to_device, None);
        }
        let Some(line) = paint(p.outline) else {
            return;
        };
        self.pixmap
            .stroke_path(&shape, &line, &stroke(p), self.to_device, None);
        for head in triangle_caps(p) {
            self.pixmap
                .fill_path(&head, &line, FillRule::Winding, self.to_device, None);
        }
    }
}

fn paint(colour: Colour) -> Option<Paint<'static>> {
    let (r, g, b) = colour.components()?;
    let mut paint = Paint::default();
    paint.set_color(Color::from_rgba8(r, g, b, 255));
    paint.anti_alias = true;
    Some(paint)
}

/// The path elements as a tiny-skia path in draw units.
pub fn outline(elements: &[Element]) -> Option<SkPath> {
    let mut b = PathBuilder::new();
    let f = |p: Point| (p.x as f32, p.y as f32);
    for e in elements {
        match *e {
            Element::Move(p) => {
                let (x, y) = f(p);
                b.move_to(x, y);
            }
            Element::Line(p) => {
                let (x, y) = f(p);
                b.line_to(x, y);
            }
            Element::Curve(c1, c2, p) => {
                let ((x1, y1), (x2, y2), (x, y)) = (f(c1), f(c2), f(p));
                b.cubic_to(x1, y1, x2, y2, x, y);
            }
            Element::Close => b.close(),
        }
    }
    b.finish()
}

fn stroke(p: &Path) -> Stroke {
    let cap = match p.end_cap() {
        Cap::Butt | Cap::Triangle => LineCap::Butt,
        Cap::Round => LineCap::Round,
        Cap::Square => LineCap::Square,
    };
    let join = match p.join() {
        Join::Mitred => LineJoin::Miter,
        Join::Round => LineJoin::Round,
        Join::Bevelled => LineJoin::Bevel,
    };
    let dash = p.dash.as_ref().and_then(|d| {
        let mut lengths: Vec<f32> = d.pattern.iter().map(|&l| l as f32).collect();
        if lengths.len() % 2 == 1 {
            lengths.extend_from_within(..);
        }
        StrokeDash::new(lengths, d.offset as f32)
    });
    Stroke {
        width: p.width as f32,
        line_cap: cap,
        line_join: join,
        dash,
        ..Stroke::default()
    }
}

/// Arrowheads for open sub-paths whose start or end cap is a triangle.
pub(crate) fn triangle_caps(p: &Path) -> Vec<SkPath> {
    let (want_start, want_end) = (p.start_cap() == Cap::Triangle, p.end_cap() == Cap::Triangle);
    if !want_start && !want_end {
        return Vec::new();
    }
    let (tw, tl) = p.triangle();
    let width = p.width.max(160) as f32;
    let size = (width * f32::from(tw) / 16.0, width * f32::from(tl) / 16.0);
    let mut heads = Vec::new();
    for sub in open_subpaths(&p.elements) {
        let ends = [
            (want_start, sub.first().copied(), sub.get(1).copied()),
            (
                want_end,
                sub.last().copied(),
                sub.iter().rev().nth(1).copied(),
            ),
        ];
        for (wanted, tip, from) in ends {
            if let (true, Some(tip), Some(from)) = (wanted, tip, from) {
                heads.extend(arrowhead(from, tip, size));
            }
        }
    }
    heads
}

/// The points of every sub-path that is not closed, in order.
fn open_subpaths(elements: &[Element]) -> Vec<Vec<Point>> {
    let mut subs: Vec<(Vec<Point>, bool)> = Vec::new();
    for e in elements {
        match e {
            Element::Move(p) => subs.push((vec![*p], false)),
            Element::Close => {
                if let Some(last) = subs.last_mut() {
                    last.1 = true;
                }
            }
            _ => {
                if let Some(last) = subs.last_mut() {
                    last.0.extend(e.points());
                }
            }
        }
    }
    subs.into_iter()
        .filter(|(_, closed)| !closed)
        .map(|(points, _)| dedup_ends(points))
        .collect()
}

fn dedup_ends(mut points: Vec<Point>) -> Vec<Point> {
    points.dedup();
    points
}

/// A triangle pointing from `from` towards `tip`, its base centred on
/// `tip`, `size` half-width and length.
fn arrowhead(from: Point, tip: Point, (half, length): (f32, f32)) -> Option<SkPath> {
    let (dx, dy) = ((tip.x - from.x) as f32, (tip.y - from.y) as f32);
    let len = dx.hypot(dy);
    if len == 0.0 {
        return None;
    }
    let (ux, uy) = (dx / len, dy / len);
    let (tx, ty) = (tip.x as f32, tip.y as f32);
    let mut b = PathBuilder::new();
    b.move_to(tx - uy * half, ty + ux * half);
    b.line_to(tx + ux * length, ty + uy * length);
    b.line_to(tx + uy * half, ty - ux * half);
    b.close();
    b.finish()
}

/// Converts premultiplied RGBA pixels on an opaque background to
/// `0x00RRGGBB`.
pub fn to_rgb(rgba: &[u8], out: &mut [u32]) {
    for (&[r, g, b, _], o) in rgba.as_chunks::<4>().0.iter().zip(out) {
        *o = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::{Bbox, Dash};
    use tiny_skia::Pixmap;
    use wimp::font::Font;

    fn square(fill: Colour, outline: Colour) -> Path {
        Path {
            high: 0,
            bbox: Bbox::new(0, 0, 10, 10),
            fill,
            outline,
            width: 2,
            style: 0,
            dash: None,
            elements: vec![
                Element::Move(Point::new(2, 2)),
                Element::Line(Point::new(8, 2)),
                Element::Line(Point::new(8, 8)),
                Element::Line(Point::new(2, 8)),
                Element::Close,
            ],
        }
    }

    fn pixels(objects: Vec<Object>) -> Vec<u32> {
        let mut pixmap = Pixmap::new(10, 10).expect("pixmap");
        pixmap.fill(Color::WHITE);
        let drawing = Drawing {
            objects,
            ..Drawing::default()
        };
        let font = Font::spleen();
        let typeface = Typeface {
            fonts: &Fonts::none(),
            system: font.base(),
            pictures: &Default::default(),
        };
        let flip = SkTransform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, 10.0);
        render(&drawing, &typeface, &mut pixmap.as_mut(), flip, 0);
        let mut out = vec![0; 100];
        to_rgb(pixmap.data(), &mut out);
        out
    }

    #[test]
    fn fills_and_outlines() {
        let red = Colour::rgb(255, 0, 0);
        let cases = [
            (square(red, Colour::NONE), 0xFF0000, 0xFFFFFF),
            (square(Colour::NONE, Colour::BLACK), 0xFFFFFF, 0x000000),
            (square(red, Colour::BLACK), 0xFF0000, 0x000000),
        ];
        for (path, centre, edge) in cases {
            let px = pixels(vec![Object::Path(path)]);
            let at = |x: usize, y_up: usize| px[(9 - y_up) * 10 + x];
            assert_eq!((at(5, 5), at(5, 1)), (centre, edge), "{px:06x?}");
            assert_eq!(at(0, 0), 0xFFFFFF, "outside stays white");
        }
    }

    #[test]
    fn open_subpaths_skip_closed_ones() {
        let mut elements = square(Colour::NONE, Colour::BLACK).elements;
        elements.extend([
            Element::Move(Point::new(0, 0)),
            Element::Line(Point::new(5, 0)),
            Element::Line(Point::new(5, 0)),
            Element::Curve(Point::new(6, 0), Point::new(7, 1), Point::new(7, 2)),
        ]);
        let want = vec![vec![
            Point::new(0, 0),
            Point::new(5, 0),
            Point::new(6, 0),
            Point::new(7, 1),
            Point::new(7, 2),
        ]];
        assert_eq!(open_subpaths(&elements), want);
    }

    #[test]
    fn odd_dash_patterns_repeat() {
        let p = Path {
            dash: Some(Dash {
                offset: 0,
                pattern: vec![3],
            }),
            ..square(Colour::NONE, Colour::BLACK)
        };
        assert!(stroke(&p).dash.is_some());
    }

    #[test]
    fn arrowheads_point_along_the_line() {
        let head = arrowhead(Point::new(0, 0), Point::new(10, 0), (2.0, 4.0)).expect("head");
        let b = head.bounds();
        assert_eq!(
            (b.left(), b.top(), b.right(), b.bottom()),
            (10.0, -2.0, 14.0, 2.0)
        );
    }
}
