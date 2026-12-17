// SPDX-License-Identifier: GPL-3.0-only
//! Writing a drawing as SVG from its [vector pieces](crate::vector):
//! paths keep their style, text and text areas are outlines, sprites are
//! embedded as PNG and JPEGs as they are. Coordinates are in points, the
//! page is the box around what is exported.

use std::fmt::Write;

use crate::drawfile::{Cap, Drawing, Join};
use crate::png;
use crate::render::Typeface;
use crate::vector::{self, Piece, Pixels, Seg, Stroke, compose, num};

/// Draw units per point.
const PT: f64 = 640.0;
/// Width of Draw's thinnest line, in points.
const THIN: f64 = 0.25;

/// The SVG of the top-level objects of `drawing` not on a layer set in
/// `hidden_layers`.
pub fn export(drawing: &Drawing, typeface: &Typeface, hidden_layers: u32) -> String {
    let bbox = vector::bbox(drawing, hidden_layers);
    let mut w = Writer {
        out: String::new(),
        to_page: [
            1.0 / PT,
            0.0,
            0.0,
            -1.0 / PT,
            -f64::from(bbox.x0) / PT,
            f64::from(bbox.y1) / PT,
        ],
    };
    let (width, height) = (
        num(f64::from(bbox.x1 - bbox.x0) / PT),
        num(f64::from(bbox.y1 - bbox.y0) / PT),
    );
    let _ = write!(
        w.out,
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <svg xmlns=\"http://www.w3.org/2000/svg\" \
         xmlns:xlink=\"http://www.w3.org/1999/xlink\" \
         width=\"{width}pt\" height=\"{height}pt\" viewBox=\"0 0 {width} {height}\">\n"
    );
    for piece in vector::pieces(drawing, typeface, hidden_layers) {
        w.piece(&piece);
    }
    w.out.push_str("</svg>\n");
    w.out
}

struct Writer {
    out: String,
    /// Draw units to page points, y down.
    to_page: [f64; 6],
}

impl Writer {
    fn at(&self, x: f64, y: f64) -> String {
        let [a, b, c, d, e, f] = self.to_page;
        format!("{} {}", num(a * x + c * y + e), num(b * x + d * y + f))
    }

    fn piece(&mut self, piece: &Piece) {
        match piece {
            Piece::Shape {
                segs,
                fill,
                even_odd,
                stroke,
            } => {
                let d = self.d(segs);
                let fill = fill.map_or_else(|| "none".into(), hex);
                let _ = write!(self.out, "<path d=\"{d}\" fill=\"{fill}\"");
                if *even_odd {
                    self.out.push_str(" fill-rule=\"evenodd\"");
                }
                if let Some(stroke) = stroke {
                    self.stroke(stroke);
                }
                self.out.push_str("/>\n");
            }
            Piece::Picture {
                width,
                height,
                place,
                pixels,
            } => {
                let (href, smooth) = match pixels {
                    Pixels::Rgba(rgba) => (
                        data_uri("image/png", &png::encode(*width, *height, rgba)),
                        " image-rendering=\"pixelated\"",
                    ),
                    Pixels::Jpeg(bytes) => (data_uri("image/jpeg", bytes), ""),
                };
                let m = compose(self.to_page, *place).map(num).join(" ");
                let _ = writeln!(
                    self.out,
                    "<image width=\"{width}\" height=\"{height}\" transform=\"matrix({m})\"{smooth} \
                     preserveAspectRatio=\"none\" xlink:href=\"{href}\"/>"
                );
            }
            Piece::Group(inner) => {
                self.out.push_str("<g>\n");
                inner.iter().for_each(|p| self.piece(p));
                self.out.push_str("</g>\n");
            }
        }
    }

    fn d(&self, segs: &[Seg]) -> String {
        let parts: Vec<String> = segs
            .iter()
            .map(|seg| match *seg {
                Seg::Move(x, y) => format!("M {}", self.at(x, y)),
                Seg::Line(x, y) => format!("L {}", self.at(x, y)),
                Seg::Curve([ax, ay, bx, by, x, y]) => format!(
                    "C {} {} {}",
                    self.at(ax, ay),
                    self.at(bx, by),
                    self.at(x, y)
                ),
                Seg::Close => "Z".into(),
            })
            .collect();
        parts.join(" ")
    }

    fn stroke(&mut self, s: &Stroke) {
        let width = if s.width == 0.0 { THIN } else { s.width / PT };
        let _ = write!(
            self.out,
            " stroke=\"{}\" stroke-width=\"{}\" stroke-linecap=\"{}\" stroke-linejoin=\"{}\"",
            hex(s.colour),
            num(width),
            cap(s.cap),
            join(s.join),
        );
        if let Some((lengths, offset)) = &s.dash {
            let lengths: Vec<String> = lengths.iter().map(|&l| num(l / PT)).collect();
            let _ = write!(
                self.out,
                " stroke-dasharray=\"{}\" stroke-dashoffset=\"{}\"",
                lengths.join(" "),
                num(offset / PT),
            );
        }
    }
}

fn cap(c: Cap) -> &'static str {
    match c {
        Cap::Butt | Cap::Triangle => "butt",
        Cap::Round => "round",
        Cap::Square => "square",
    }
}

fn join(j: Join) -> &'static str {
    match j {
        Join::Mitred => "miter",
        Join::Round => "round",
        Join::Bevelled => "bevel",
    }
}

fn hex((r, g, b): (u8, u8, u8)) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn data_uri(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64(bytes))
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::drawfile::{Bbox, Colour, Dash, Object, Opaque, Path, Point};
    use crate::edit;
    use crate::style::Style;

    fn export_objects(objects: Vec<Object>) -> String {
        let config = Config::builtin();
        let drawing = Drawing {
            objects,
            ..Drawing::default()
        };
        export(&drawing, &config.typeface(), 0)
    }

    /// A 1 by 1 inch square whose bottom left is at `x, y` inches.
    fn square(x: i32, y: i32, style: impl FnOnce(&mut Path)) -> Object {
        let inch = 46080;
        let corner = |dx: i32, dy: i32| Point::new((x + dx) * inch, (y + dy) * inch);
        let mut p = Style::default().path(edit::rectangle(corner(0, 0), corner(1, 1)));
        style(&mut p);
        p.bbox = edit::path_bbox(&p);
        Object::Path(p)
    }

    #[test]
    fn paths_keep_their_style_in_points() {
        let svg = export_objects(vec![
            square(0, 0, |p| {
                p.fill = Colour::rgb(255, 0, 0);
                p.outline = Colour::NONE;
            }),
            square(1, 1, |p| {
                p.width = 640;
                p.dash = Some(Dash {
                    offset: 0,
                    pattern: vec![1280, 640],
                });
            }),
        ]);
        let cases = [
            "width=\"144.5pt\" height=\"144.5pt\" viewBox=\"0 0 144.5 144.5\"",
            "<path d=\"M 0 144.5 L 72 144.5 L 72 72.5 L 0 72.5 Z\" fill=\"#ff0000\"/>",
            "fill=\"none\" stroke=\"#000000\" stroke-width=\"1\"",
            "stroke-dasharray=\"2 1\" stroke-dashoffset=\"0\"",
        ];
        for want in cases {
            assert!(svg.contains(want), "{want}\n{svg}");
        }
    }

    #[test]
    fn hidden_layers_are_left_out() {
        let config = Config::builtin();
        let mut on_two = square(0, 0, |_| {});
        on_two.set_layer(2);
        let drawing = Drawing {
            objects: vec![on_two, square(2, 0, |_| {})],
            ..Drawing::default()
        };
        let svg = export(&drawing, &config.typeface(), 1 << 2);
        assert_eq!(svg.matches("<path").count(), 1, "{svg}");
    }

    #[test]
    fn sprites_are_embedded_as_png() {
        let sprite = crate::images::tests::make_sprite(32, 1, &[vec![0x00FF_0000]], None, &[]);
        let svg = export_objects(vec![Object::Opaque(Opaque {
            high: 0,
            kind: 5,
            bbox: Bbox::new(0, 0, 4608, 4608),
            data: sprite,
        })]);
        assert!(
            svg.contains("xlink:href=\"data:image/png;base64,iVBORw0KGgo"),
            "{svg}"
        );
        assert!(
            svg.contains("transform=\"matrix(7.2 0 0 7.2 0 0)\""),
            "{svg}"
        );
    }

    #[test]
    fn helpers() {
        let cases = [
            (&b"Man"[..], "TWFu"),
            (b"Ma", "TWE="),
            (b"M", "TQ=="),
            (b"", ""),
        ];
        for (bytes, want) in cases {
            assert_eq!(base64(bytes), want);
        }
    }
}
