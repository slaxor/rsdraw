// SPDX-License-Identifier: GPL-3.0-only
//! Writing a drawing as a one-page PDF from its [vector
//! pieces](crate::vector): the page is the paper at true size, with the
//! drawing where it sits on the paper, ready to print 1:1. PDF and Draw
//! both have y going up, so draw units go in as they are, scaled to
//! points once. Nothing is compressed, JPEGs stay JPEGs.

use std::fmt::Write;

use crate::drawfile::{Bbox, Cap, Drawing, Join};
use crate::render::Typeface;
use crate::vector::{self, Piece, Pixels, Seg, Stroke, compose, num};

/// Draw units per point.
const PT: f64 = 640.0;
/// Draw's mitre limit.
const MITRE_LIMIT: u32 = 10;

/// The PDF of what is shown of `drawing` (top-level objects not on a
/// layer set in `hidden_layers`) on a page the size of `paper`.
pub fn export(drawing: &Drawing, typeface: &Typeface, hidden_layers: u32, paper: Bbox) -> Vec<u8> {
    let mut w = Writer::default();
    let to_points = [
        1.0 / PT,
        0.0,
        0.0,
        1.0 / PT,
        -f64::from(paper.x0) / PT,
        -f64::from(paper.y0) / PT,
    ];
    let _ = writeln!(
        w.content,
        "{} cm",
        to_points.map(|v| format!("{v:.7}")).join(" ")
    );
    for piece in vector::pieces(drawing, typeface, hidden_layers) {
        w.piece(&piece);
    }
    let size = [paper.x1 - paper.x0, paper.y1 - paper.y0].map(|v| num(f64::from(v) / PT));
    w.finish(&size)
}

#[derive(Default)]
struct Writer {
    content: String,
    /// Image objects, numbered from [`FIRST_IMAGE`] on.
    images: Vec<Vec<u8>>,
    /// Names of the images the page draws, with their object numbers.
    names: Vec<(String, usize)>,
}

const CATALOG: usize = 1;
const PAGES: usize = 2;
const PAGE: usize = 3;
const CONTENT: usize = 4;
const FIRST_IMAGE: usize = 5;

impl Writer {
    fn piece(&mut self, piece: &Piece) {
        match piece {
            Piece::Shape {
                segs,
                fill,
                even_odd,
                stroke,
            } => self.shape(segs, *fill, *even_odd, stroke.as_ref()),
            Piece::Picture {
                width,
                height,
                place,
                pixels,
            } => {
                let name = self.image(*width, *height, pixels);
                let (w, h) = (f64::from(*width), f64::from(*height));
                let m = compose(*place, [w, 0.0, 0.0, -h, 0.0, h])
                    .map(num)
                    .join(" ");
                let _ = writeln!(self.content, "q {m} cm /{name} Do Q");
            }
            Piece::Group(inner) => inner.iter().for_each(|p| self.piece(p)),
        }
    }

    fn shape(
        &mut self,
        segs: &[Seg],
        fill: Option<(u8, u8, u8)>,
        even_odd: bool,
        stroke: Option<&Stroke>,
    ) {
        let c = &mut self.content;
        c.push_str("q\n");
        if let Some(rgb) = fill {
            let _ = writeln!(c, "{} rg", colour(rgb));
        }
        if let Some(s) = stroke {
            let _ = writeln!(
                c,
                "{} RG {} w {} J {} j {MITRE_LIMIT} M",
                colour(s.colour),
                num(s.width),
                cap(s.cap),
                join(s.join),
            );
            if let Some((lengths, offset)) = &s.dash {
                let lengths: Vec<String> = lengths.iter().map(|&l| num(l)).collect();
                let _ = writeln!(c, "[{}] {} d", lengths.join(" "), num(*offset));
            }
        }
        for seg in segs {
            let _ = match *seg {
                Seg::Move(x, y) => writeln!(c, "{} {} m", num(x), num(y)),
                Seg::Line(x, y) => writeln!(c, "{} {} l", num(x), num(y)),
                Seg::Curve(p) => writeln!(c, "{} c", p.map(num).join(" ")),
                Seg::Close => writeln!(c, "h"),
            };
        }
        let paint = match (fill.is_some(), stroke.is_some(), even_odd) {
            (true, true, false) => "B",
            (true, true, true) => "B*",
            (true, false, false) => "f",
            (true, false, true) => "f*",
            (false, true, _) => "S",
            (false, false, _) => "n",
        };
        let _ = writeln!(c, "{paint}\nQ");
    }

    /// Adds an image object (and its mask) and returns its name.
    fn image(&mut self, width: u32, height: u32, pixels: &Pixels) -> String {
        let object = |dict: String, data: &[u8]| stream(&dict, data);
        let image = match pixels {
            Pixels::Jpeg(bytes) => {
                let space = match jpeg_components(bytes) {
                    Some(1) => "/DeviceGray",
                    Some(4) => "/DeviceCMYK /Decode [1 0 1 0 1 0 1 0]",
                    _ => "/DeviceRGB",
                };
                let dict = format!(
                    "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                     /ColorSpace {space} /BitsPerComponent 8 /Filter /DCTDecode"
                );
                object(dict, bytes)
            }
            Pixels::Rgba(rgba) => {
                let rgb: Vec<u8> = rgba.chunks(4).flat_map(|p| p[..3].to_vec()).collect();
                let alpha: Vec<u8> = rgba.chunks(4).map(|p| p[3]).collect();
                let mut dict = format!(
                    "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                     /ColorSpace /DeviceRGB /BitsPerComponent 8"
                );
                if alpha.iter().any(|&a| a < 255) {
                    let mask = format!(
                        "/Type /XObject /Subtype /Image /Width {width} /Height {height} \
                         /ColorSpace /DeviceGray /BitsPerComponent 8"
                    );
                    self.images.push(object(mask, &alpha));
                    let _ = write!(dict, " /SMask {} 0 R", FIRST_IMAGE + self.images.len() - 1);
                }
                object(dict, &rgb)
            }
        };
        self.images.push(image);
        let number = FIRST_IMAGE + self.images.len() - 1;
        let name = format!("Im{}", self.names.len());
        self.names.push((name.clone(), number));
        name
    }

    /// The whole file around the page of `size` points.
    fn finish(self, [w, h]: &[String; 2]) -> Vec<u8> {
        let xobjects: String = self
            .names
            .iter()
            .map(|(name, n)| format!(" /{name} {n} 0 R"))
            .collect();
        let objects: Vec<Vec<u8>> = [
            format!("<< /Type /Catalog /Pages {PAGES} 0 R >>").into_bytes(),
            format!("<< /Type /Pages /Kids [{PAGE} 0 R] /Count 1 >>").into_bytes(),
            format!(
                "<< /Type /Page /Parent {PAGES} 0 R /MediaBox [0 0 {w} {h}] \
                 /Contents {CONTENT} 0 R /Resources << /XObject <<{xobjects} >> >> >>"
            )
            .into_bytes(),
            stream("", self.content.as_bytes()),
        ]
        .into_iter()
        .chain(self.images)
        .collect();
        let mut out = b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n".to_vec();
        let mut offsets = Vec::with_capacity(objects.len());
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(body);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref = out.len();
        let mut table = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
        for offset in offsets {
            let _ = writeln!(table, "{offset:010} 00000 n ");
        }
        let _ = write!(
            table,
            "trailer\n<< /Size {} /Root {CATALOG} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1
        );
        out.extend_from_slice(table.as_bytes());
        out
    }
}

/// A stream object with `dict` entries besides its length.
fn stream(dict: &str, data: &[u8]) -> Vec<u8> {
    let mut out = format!("<< {dict} /Length {} >>\nstream\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\nendstream");
    out
}

/// The number of colour components of a JPEG, from its frame header.
fn jpeg_components(jpeg: &[u8]) -> Option<u8> {
    let mut at = 2;
    loop {
        let (&[0xFF, marker], rest) = jpeg.get(at..)?.split_first_chunk::<2>()? else {
            return None;
        };
        let len = usize::from(u16::from_be_bytes([*rest.first()?, *rest.get(1)?]));
        let frame = matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC);
        if frame {
            return rest.get(7).copied();
        }
        at += 2 + len;
    }
}

fn colour((r, g, b): (u8, u8, u8)) -> String {
    [r, g, b].map(|v| num(f64::from(v) / 255.0)).join(" ")
}

fn cap(c: Cap) -> u8 {
    match c {
        Cap::Butt | Cap::Triangle => 0,
        Cap::Round => 1,
        Cap::Square => 2,
    }
}

fn join(j: Join) -> u8 {
    match j {
        Join::Mitred => 0,
        Join::Round => 1,
        Join::Bevelled => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::drawfile::{Colour, Object, Opaque, Point};
    use crate::style::Style;
    use crate::{edit, view};

    fn pdf_bytes(objects: Vec<Object>) -> Vec<u8> {
        let config = Config::builtin();
        let drawing = Drawing {
            objects,
            ..Drawing::default()
        };
        export(&drawing, &config.typeface(), 0, view::paper(4, false))
    }

    fn pdf_of(objects: Vec<Object>) -> String {
        String::from_utf8_lossy(&pdf_bytes(objects)).into_owned()
    }

    fn square() -> Object {
        let mut p =
            Style::default().path(edit::rectangle(Point::new(0, 0), Point::new(6400, 6400)));
        p.fill = Colour::rgb(255, 0, 0);
        p.bbox = edit::path_bbox(&p);
        Object::Path(p)
    }

    #[test]
    fn a4_page_in_points_with_draw_units_scaled_once() {
        let pdf = pdf_of(vec![square()]);
        let cases = [
            "%PDF-1.4",
            "/MediaBox [0 0 595.275 841.889]",
            "0.0015625 0.0000000 0.0000000 0.0015625 -0.0000000 -0.0000000 cm",
            "1 0 0 rg",
            "0 0 m\n6400 0 l\n6400 6400 l\n0 6400 l\nh\nB",
        ];
        for want in cases {
            assert!(pdf.contains(want), "{want}\n{pdf}");
        }
    }

    #[test]
    fn the_cross_reference_points_at_every_object() {
        let pdf = pdf_bytes(vec![square()]);
        let ascii = |at: usize| String::from_utf8_lossy(&pdf[at..]).into_owned();
        let tail = pdf.len() - 32;
        let xref: usize = ascii(tail)
            .split("startxref\n")
            .nth(1)
            .and_then(|t| t.lines().next()?.parse().ok())
            .expect("startxref");
        let table = ascii(xref);
        assert!(table.starts_with("xref\n0 5\n"), "{table}");
        for (n, line) in (1..).zip(table.lines().skip(3).take(4)) {
            let at: usize = line[..10].parse().expect("an offset");
            assert!(ascii(at).starts_with(&format!("{n} 0 obj")), "object {n}");
        }
    }

    #[test]
    fn sprites_with_a_mask_get_a_soft_mask() {
        let sprite = crate::images::tests::make_sprite(
            32,
            1,
            &[vec![0x00FF_0000]],
            Some(&[vec![false]]),
            &[],
        );
        let pdf = pdf_of(vec![Object::Opaque(Opaque {
            high: 0,
            kind: 5,
            bbox: crate::drawfile::Bbox::new(0, 0, 4608, 4608),
            data: sprite,
        })]);
        assert!(pdf.contains("/SMask 5 0 R"), "{pdf}");
        assert!(pdf.contains("/Im0 6 0 R"), "{pdf}");
        assert!(pdf.contains("/Im0 Do"), "{pdf}");
    }

    #[test]
    fn jpeg_colour_components() {
        let frame = |marker: u8, components: u8| {
            let mut j = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0];
            j.extend_from_slice(&[0xFF, marker, 0, 8, 8, 0, 1, 0, 1, components]);
            j
        };
        let cases = [
            (frame(0xC0, 3), Some(3)),
            (frame(0xC2, 1), Some(1)),
            (frame(0xC4, 3), None),
        ];
        for (jpeg, want) in cases {
            assert_eq!(jpeg_components(&jpeg), want);
        }
    }
}
