// SPDX-License-Identifier: GPL-3.0-only
//! A drawing as vector pieces for export: shapes with their fill and
//! outline, and pictures with where they go, all in draw units. Text and
//! text areas become the outlines of the glyphs rsdraw draws, so the
//! exports look the same without the original fonts. SVG and PDF are written
//! from these.

use tiny_skia::{Path as SkPath, PathSegment};

use crate::drawfile::{Bbox, Cap, Colour, Drawing, Element, Join, Object, Opaque, Path};
use crate::images::{self, JPEG};
use crate::render::{self, Typeface};
use crate::{edit, text, textarea};

/// One step of an outline, in draw units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Seg {
    Move(f64, f64),
    Line(f64, f64),
    /// Two control points and the end point.
    Curve([f64; 6]),
    Close,
}

/// How an outline is drawn along.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub colour: (u8, u8, u8),
    /// In draw units; 0 is the thinnest line the device draws.
    pub width: f64,
    pub cap: Cap,
    pub join: Join,
    /// Dash lengths and offset, in draw units.
    pub dash: Option<(Vec<f64>, f64)>,
}

/// The pixels of a picture.
#[derive(Clone, Debug, PartialEq)]
pub enum Pixels {
    /// Straight RGBA, rows top first.
    Rgba(Vec<u8>),
    /// A JPEG file as it is.
    Jpeg(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Shape {
        segs: Vec<Seg>,
        fill: Option<(u8, u8, u8)>,
        even_odd: bool,
        stroke: Option<Stroke>,
    },
    Picture {
        width: u32,
        height: u32,
        /// Maps pixels (from the top left, y down) to draw units, as
        /// `a b c d e f`: `x' = a·x + c·y + e`, `y' = b·x + d·y + f`.
        place: [f64; 6],
        pixels: Pixels,
    },
    Group(Vec<Piece>),
}

/// The top-level objects of `drawing` that are shown: selectable and not
/// on a layer set in `hidden_layers`.
pub fn shown(drawing: &Drawing, hidden_layers: u32) -> impl Iterator<Item = &Object> {
    drawing
        .objects
        .iter()
        .filter(move |o| hidden_layers >> o.layer() & 1 == 0 && edit::selectable(o))
}

/// The box around what is shown.
pub fn bbox(drawing: &Drawing, hidden_layers: u32) -> Bbox {
    shown(drawing, hidden_layers)
        .filter_map(Object::bbox)
        .reduce(Bbox::union)
        .unwrap_or_default()
}

/// What is shown of `drawing`, as pieces in drawing order.
pub fn pieces(drawing: &Drawing, typeface: &Typeface, hidden_layers: u32) -> Vec<Piece> {
    let table = drawing.fonts();
    shown(drawing, hidden_layers)
        .flat_map(|o| object(o, typeface, table))
        .collect()
}

fn object(
    o: &Object,
    typeface: &Typeface,
    table: Option<&crate::drawfile::FontTable>,
) -> Vec<Piece> {
    match o {
        Object::Path(p) => path(p),
        Object::Text(t) => {
            let shape = text::shape(t, typeface.fonts, table, typeface.system);
            glyphs(shape.path.as_ref(), t.colour).into_iter().collect()
        }
        Object::Group(g) => {
            let inner = g
                .objects
                .iter()
                .flat_map(|o| object(o, typeface, table))
                .collect();
            vec![Piece::Group(inner)]
        }
        Object::Tagged(t) => object(&t.object, typeface, table),
        Object::Opaque(o) if o.kind == 9 => {
            let laid = textarea::layout(&o.data, typeface);
            laid.lines
                .iter()
                .filter_map(|t| {
                    let shape = text::shape(t, typeface.fonts, Some(&laid.table), typeface.system);
                    glyphs(shape.path.as_ref(), t.colour)
                })
                .collect()
        }
        Object::Opaque(o) => picture(o).into_iter().collect(),
        Object::FontTable(_) => Vec::new(),
    }
}

fn path(p: &Path) -> Vec<Piece> {
    let segs = p
        .elements
        .iter()
        .map(|e| {
            let f = |q: crate::drawfile::Point| (f64::from(q.x), f64::from(q.y));
            match *e {
                Element::Move(q) => Seg::Move(f(q).0, f(q).1),
                Element::Line(q) => Seg::Line(f(q).0, f(q).1),
                Element::Curve(a, b, q) => {
                    let ((ax, ay), (bx, by), (x, y)) = (f(a), f(b), f(q));
                    Seg::Curve([ax, ay, bx, by, x, y])
                }
                Element::Close => Seg::Close,
            }
        })
        .collect();
    let stroke = p.outline.components().map(|colour| Stroke {
        colour,
        width: f64::from(p.width),
        cap: p.end_cap(),
        join: p.join(),
        dash: p.dash.as_ref().map(|d| {
            let lengths = d.pattern.iter().map(|&l| f64::from(l)).collect();
            (lengths, f64::from(d.offset))
        }),
    });
    let mut pieces = vec![Piece::Shape {
        segs,
        fill: p.fill.components(),
        even_odd: p.even_odd(),
        stroke,
    }];
    if p.outline.components().is_some() {
        let heads = render::triangle_caps(p);
        pieces.extend(heads.iter().filter_map(|h| glyphs(Some(h), p.outline)));
    }
    pieces
}

/// A filled outline from tiny-skia, quadratic curves made cubic.
fn glyphs(path: Option<&SkPath>, fill: Colour) -> Option<Piece> {
    let (path, fill) = (path?, fill.components()?);
    let mut segs = Vec::new();
    let mut at = (0.0, 0.0);
    for segment in path.segments() {
        let f = |p: tiny_skia::Point| (f64::from(p.x), f64::from(p.y));
        let seg = match segment {
            PathSegment::MoveTo(p) => Seg::Move(f(p).0, f(p).1),
            PathSegment::LineTo(p) => Seg::Line(f(p).0, f(p).1),
            PathSegment::QuadTo(q, p) => {
                let ((qx, qy), (x, y)) = (f(q), f(p));
                let third = |from: f64, to: f64| from + 2.0 / 3.0 * (to - from);
                Seg::Curve([
                    third(at.0, qx),
                    third(at.1, qy),
                    third(x, qx),
                    third(y, qy),
                    x,
                    y,
                ])
            }
            PathSegment::CubicTo(a, b, p) => {
                let ((ax, ay), (bx, by), (x, y)) = (f(a), f(b), f(p));
                Seg::Curve([ax, ay, bx, by, x, y])
            }
            PathSegment::Close => Seg::Close,
        };
        at = match seg {
            Seg::Move(x, y) | Seg::Line(x, y) | Seg::Curve([.., x, y]) => (x, y),
            Seg::Close => at,
        };
        segs.push(seg);
    }
    Some(Piece::Shape {
        segs,
        fill: Some(fill),
        even_odd: false,
        stroke: None,
    })
}

/// A sprite, transformed sprite or JPEG; other objects give nothing.
fn picture(o: &Opaque) -> Option<Piece> {
    let (image, pixels) = match o.kind {
        5 => images::sprite(&o.data).map(|i| {
            let rgba = i.rgba.clone();
            (i, Pixels::Rgba(rgba))
        })?,
        13 => {
            let sprite = o.data.get(images::TRANSFORMED_SPRITE.picture..)?;
            images::sprite(sprite).map(|i| {
                let rgba = i.rgba.clone();
                (i, Pixels::Rgba(rgba))
            })?
        }
        16 => {
            let image = images::jpeg(&o.data)?;
            let len = usize::try_from(images::word(&o.data, 40)?).ok()?;
            let bytes = o.data.get(JPEG.picture..JPEG.picture + len)?;
            (image, Pixels::Jpeg(bytes.to_vec()))
        }
        _ => return None,
    };
    let (w, h) = (f64::from(image.width), f64::from(image.height));
    let place = match images::layout(o.kind) {
        None => {
            let b = o.bbox;
            let (bw, bh) = (f64::from(b.x1 - b.x0), f64::from(b.y1 - b.y0));
            [bw / w, 0.0, 0.0, -bh / h, f64::from(b.x0), f64::from(b.y1)]
        }
        Some(layout) => {
            let [a, b, c, d, e, f] = images::matrix(&o.data, layout.matrix)?.0.map(f64::from);
            let k = 65536.0;
            let (px, py) = image.pixel;
            compose(
                [a / k, b / k, c / k, d / k, e, f],
                [px, 0.0, 0.0, -py, 0.0, h * py],
            )
        }
    };
    Some(Piece::Picture {
        width: image.width,
        height: image.height,
        place,
        pixels,
    })
}

/// `m` after `n`, as matrices `a b c d e f`.
pub fn compose(m: [f64; 6], n: [f64; 6]) -> [f64; 6] {
    let [a, b, c, d, e, f] = m;
    let [p, q, r, s, t, u] = n;
    [
        a * p + c * q,
        b * p + d * q,
        a * r + c * s,
        b * r + d * s,
        a * t + c * u + e,
        b * t + d * u + f,
    ]
}

/// `v` with at most three decimals and no trailing zeros.
pub fn num(v: f64) -> String {
    let text = format!("{v:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" {
        "0".into()
    } else {
        text.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quadratic_glyph_curves_become_cubic() {
        let mut b = tiny_skia::PathBuilder::new();
        b.move_to(0.0, 0.0);
        b.quad_to(3.0, 3.0, 6.0, 0.0);
        let path = b.finish().expect("a path");
        let Some(Piece::Shape { segs, .. }) = glyphs(Some(&path), Colour::BLACK) else {
            panic!("a shape");
        };
        assert_eq!(segs[1], Seg::Curve([2.0, 2.0, 4.0, 2.0, 6.0, 0.0]));
    }

    #[test]
    fn helpers() {
        let m = [2.0, 0.0, 0.0, 3.0, 1.0, 1.0];
        assert_eq!(
            compose(m, [1.0, 0.0, 0.0, 1.0, 1.0, 1.0]),
            [2.0, 0.0, 0.0, 3.0, 3.0, 4.0]
        );
        assert_eq!([num(1.0), num(-0.0001), num(2.54321)], ["1", "0", "2.543"]);
    }
}
