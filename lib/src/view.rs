// SPDX-License-Identifier: GPL-3.0-only
//! Mapping between draw units and window pixels: zoom and scroll.
//!
//! At 1:1, one logical pixel is two OS units (512 draw units), as on a
//! standard RISC OS screen mode at 90 dpi.

use crate::drawfile::{Bbox, Point, UNITS_PER_INCH};

/// Draw units per logical pixel at 1:1.
pub const UNITS_PER_PIXEL: f64 = 512.0;

/// A4 portrait, 210 x 297 mm.
pub const PAPER: Bbox = Bbox::new(0, 0, mm(210), mm(297));

/// The paper A0 to A5 (`size` 0 to 5), portrait or landscape.
pub fn paper(size: u8, landscape: bool) -> Bbox {
    const MM: [(i32, i32); 6] = [
        (841, 1189),
        (594, 841),
        (420, 594),
        (297, 420),
        (210, 297),
        (148, 210),
    ];
    let (w, h) = MM[usize::from(size.min(5))];
    let (w, h) = if landscape { (h, w) } else { (w, h) };
    Bbox::new(0, 0, mm(w), mm(h))
}

/// Draw units for `n` millimetres.
pub const fn mm(n: i32) -> i32 {
    ((n as i64 * UNITS_PER_INCH as i64 * 10 + 127) / 254) as i32
}

/// Zoom ratio and the draw point shown at the top left of the drawing
/// area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct View {
    pub zoom: (u32, u32),
    pub left: i32,
    pub top: i32,
}

impl Default for View {
    fn default() -> Self {
        View {
            zoom: (1, 1),
            left: PAPER.x0,
            top: PAPER.y1,
        }
    }
}

impl View {
    /// Logical pixels per draw unit.
    pub fn k(&self) -> f64 {
        f64::from(self.zoom.0) / f64::from(self.zoom.1) / UNITS_PER_PIXEL
    }

    /// Pixel position of `p`, relative to the drawing area's top left.
    pub fn to_px(&self, p: Point) -> (f64, f64) {
        let k = self.k();
        (
            f64::from(p.x - self.left) * k,
            f64::from(self.top - p.y) * k,
        )
    }

    /// The draw point under pixel `x, y` of the drawing area.
    pub fn to_draw(&self, x: f64, y: f64) -> Point {
        let k = self.k();
        Point::new(
            self.left + (x / k).round() as i32,
            self.top - (y / k).round() as i32,
        )
    }

    /// Draw units to device pixels of the drawing area at `scale` device
    /// pixels per logical pixel.
    pub fn device_transform(&self, scale: u32) -> tiny_skia::Transform {
        let k = (self.k() * f64::from(scale)) as f32;
        tiny_skia::Transform::from_row(k, 0.0, 0.0, -k, -self.left as f32 * k, self.top as f32 * k)
    }

    /// The same view at another zoom, keeping the draw point under pixel
    /// `x, y` in place.
    pub fn zoomed(&self, zoom: (u32, u32), x: f64, y: f64) -> View {
        let fixed = self.to_draw(x, y);
        let mut v = View { zoom, ..*self };
        let k = v.k();
        v.left = fixed.x - (x / k).round() as i32;
        v.top = fixed.y + (y / k).round() as i32;
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixels_and_draw_units_convert_both_ways() {
        let cases = [
            ((1, 1), Point::new(1024, PAPER.y1 - 512), (2.0, 1.0)),
            ((2, 1), Point::new(1024, PAPER.y1 - 512), (4.0, 2.0)),
            ((1, 2), Point::new(2048, PAPER.y1 - 4096), (2.0, 4.0)),
        ];
        for (zoom, p, px) in cases {
            let v = View {
                zoom,
                ..View::default()
            };
            assert_eq!(v.to_px(p), px, "{zoom:?}");
            assert_eq!(v.to_draw(px.0, px.1), p, "{zoom:?}");
        }
    }

    #[test]
    fn zooming_keeps_the_point_under_the_pointer() {
        let v = View::default();
        let under = v.to_draw(100.0, 50.0);
        for zoom in [(4, 1), (1, 4), (3, 2)] {
            let z = v.zoomed(zoom, 100.0, 50.0);
            let again = z.to_draw(100.0, 50.0);
            assert!(
                (again.x - under.x).abs() <= 256 && (again.y - under.y).abs() <= 256,
                "{zoom:?}: {again:?} vs {under:?}"
            );
        }
    }

    #[test]
    fn paper_sizes() {
        let cases = [
            (4, false, PAPER),
            (4, true, Bbox::new(0, 0, mm(297), mm(210))),
            (0, false, Bbox::new(0, 0, mm(841), mm(1189))),
            (9, false, Bbox::new(0, 0, mm(148), mm(210))),
        ];
        for (size, landscape, want) in cases {
            assert_eq!(paper(size, landscape), want, "A{size}");
        }
    }

    #[test]
    fn millimetres() {
        assert_eq!(mm(254), UNITS_PER_INCH * 10);
        assert_eq!(PAPER, Bbox::new(0, 0, 380_976, 538_809));
    }
}
