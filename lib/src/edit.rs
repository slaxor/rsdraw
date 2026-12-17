// SPDX-License-Identifier: GPL-3.0-only
//! Changing objects: moving, scaling, recomputing bounding boxes, and
//! building new paths for the drawing tools.

use crate::drawfile::{
    Bbox, Element, FontTable, Group, Object, Opaque, Path, Point, Text, Transform,
};
use crate::images;
use crate::render::Typeface;
use crate::text;

/// Bézier control distance for a quarter circle of radius 1.
const KAPPA: f64 = 0.552_284_75;

/// A group of `objects`, unnamed, boxed around them.
pub fn group(objects: Vec<Object>) -> Object {
    Object::Group(Group {
        high: 0,
        bbox: union(&objects).unwrap_or_default(),
        name: [b' '; 12],
        objects,
    })
}

/// Moves an object by `dx, dy` draw units.
pub fn translate(object: &mut Object, dx: i32, dy: i32) {
    let shift = |p: Point| Point::new(p.x + dx, p.y + dy);
    match object {
        Object::FontTable(_) => {}
        Object::Path(p) => {
            p.bbox = p.bbox.offset(dx, dy);
            p.elements.iter_mut().for_each(|e| *e = e.map(shift));
        }
        Object::Text(t) => {
            t.bbox = t.bbox.offset(dx, dy);
            t.origin = shift(t.origin);
        }
        Object::Group(g) => {
            g.bbox = g.bbox.offset(dx, dy);
            g.objects.iter_mut().for_each(|o| translate(o, dx, dy));
        }
        Object::Tagged(t) => {
            t.bbox = t.bbox.offset(dx, dy);
            translate(&mut t.object, dx, dy);
        }
        Object::Opaque(o) => translate_opaque(o, dx, dy),
    }
}

/// Opaque objects keep positions in their data too: the matrix of
/// transformed sprites and JPEGs, the column boxes of text areas.
fn translate_opaque(o: &mut Opaque, dx: i32, dy: i32) {
    o.bbox = o.bbox.offset(dx, dy);
    let at = match o.kind {
        13 => vec![16],
        16 => vec![32],
        9 => text_area_columns(&o.data),
        _ => Vec::new(),
    };
    for offset in at {
        add_word(&mut o.data, offset, dx);
        add_word(&mut o.data, offset + 4, dy);
        if o.kind == 9 {
            add_word(&mut o.data, offset + 8, dx);
            add_word(&mut o.data, offset + 12, dy);
        }
    }
}

/// Offsets of the bounding boxes of a text area's columns.
fn text_area_columns(data: &[u8]) -> Vec<usize> {
    let mut boxes = Vec::new();
    let mut at = 0;
    while let Some(kind) = word(data, at) {
        if kind != 10 {
            break;
        }
        boxes.push(at + 8);
        at += 24;
    }
    boxes
}

fn word(data: &[u8], at: usize) -> Option<i32> {
    let b = data.get(at..at + 4)?;
    Some(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn add_word(data: &mut [u8], at: usize, delta: i32) {
    if let Some(v) = word(data, at) {
        data[at..at + 4].copy_from_slice(&(v + delta).to_le_bytes());
    }
}

/// A scaling about `anchor` by `sx, sy`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scale {
    pub anchor: Point,
    pub sx: f64,
    pub sy: f64,
}

impl Scale {
    fn point(&self, p: Point) -> Point {
        let f = |v: i32, a: i32, s: f64| a + (f64::from(v - a) * s).round() as i32;
        Point::new(
            f(p.x, self.anchor.x, self.sx),
            f(p.y, self.anchor.y, self.sy),
        )
    }

    fn bbox(&self, b: Bbox) -> Bbox {
        let (p, q) = (
            self.point(Point::new(b.x0, b.y0)),
            self.point(Point::new(b.x1, b.y1)),
        );
        Bbox::new(p.x.min(q.x), p.y.min(q.y), p.x.max(q.x), p.y.max(q.y))
    }
}

/// Scales paths, text, sprites and groups of them; bounding boxes are
/// left for [`rebox`].
pub fn scale(object: &mut Object, s: &Scale) {
    match object {
        Object::Path(p) => {
            p.elements
                .iter_mut()
                .for_each(|e| *e = e.map(|q| s.point(q)));
        }
        Object::Text(t) => {
            t.origin = s.point(t.origin);
            let size = |v: u32, f: f64| (f64::from(v) * f.abs()).round().max(1.0) as u32;
            t.size = (size(t.size.0, s.sx), size(t.size.1, s.sy));
        }
        Object::Group(g) => g.objects.iter_mut().for_each(|o| scale(o, s)),
        Object::Tagged(t) => scale(&mut t.object, s),
        Object::Opaque(o) if o.kind == 5 => o.bbox = s.bbox(o.bbox),
        Object::Opaque(o) => {
            if let Some(layout) = images::layout(o.kind) {
                images::transform_placed(&mut o.data, layout, [s.sx, 0.0, 0.0, s.sy], |p| {
                    s.point(p)
                });
            }
        }
        Object::FontTable(_) => {}
    }
}

/// A linear map about `centre` in Draw's matrix order: `x' = a·x + c·y`,
/// `y' = b·x + d·y` for `[a, b, c, d]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Linear {
    pub centre: Point,
    pub m: [f64; 4],
}

impl Linear {
    /// Rotation by `degrees`, anticlockwise.
    pub fn rotation(centre: Point, degrees: f64) -> Linear {
        let (sin, cos) = degrees.to_radians().sin_cos();
        Linear {
            centre,
            m: [cos, sin, -sin, cos],
        }
    }

    /// Mirroring left to right (`horizontal`) or top to bottom.
    pub fn mirror(centre: Point, horizontal: bool) -> Linear {
        let m = if horizontal {
            [-1.0, 0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0, -1.0]
        };
        Linear { centre, m }
    }

    fn point(&self, p: Point) -> Point {
        let [a, b, c, d] = self.m;
        let (x, y) = (
            f64::from(p.x - self.centre.x),
            f64::from(p.y - self.centre.y),
        );
        Point::new(
            self.centre.x + (a * x + c * y).round() as i32,
            self.centre.y + (b * x + d * y).round() as i32,
        )
    }

    /// The text matrix `m` followed by this map.
    fn compose(&self, m: Transform) -> Option<Transform> {
        let fixed = |v: i32| f64::from(v) / 65536.0;
        let [ma, mb, mc, md] = [m.0[0], m.0[1], m.0[2], m.0[3]].map(fixed);
        let [la, lb, lc, ld] = self.m;
        let product = [
            la * ma + lc * mb,
            lb * ma + ld * mb,
            la * mc + lc * md,
            lb * mc + ld * md,
        ];
        let [a, b, c, d] = product.map(|v| (v * 65536.0).round() as i32);
        let t = Transform([a, b, c, d, 0, 0]);
        (t != Transform::IDENTITY).then_some(t)
    }
}

/// Rotates or mirrors paths, text and pictures, also inside groups; text
/// becomes transformed text, a sprite a transformed sprite. Text areas
/// stay as they are.
/// Bounding boxes are left for [`rebox`].
pub fn linear(object: &mut Object, l: &Linear) {
    match object {
        Object::Path(p) => {
            p.elements
                .iter_mut()
                .for_each(|e| *e = e.map(|q| l.point(q)));
        }
        Object::Text(t) => {
            let m = t.transform.unwrap_or(Transform::IDENTITY);
            let start = Point::new(t.origin.x + m.0[4], t.origin.y + m.0[5]);
            t.origin = l.point(start);
            t.transform = l.compose(m);
        }
        Object::Group(g) => g.objects.iter_mut().for_each(|o| linear(o, l)),
        Object::Tagged(t) => linear(&mut t.object, l),
        Object::Opaque(o) => {
            if o.kind == 5
                && let Some(data) = images::transformed_sprite(&o.data, o.bbox)
            {
                o.kind = 13;
                o.data = data;
            }
            if let Some(layout) = images::layout(o.kind) {
                images::transform_placed(&mut o.data, layout, l.m, |p| l.point(p));
            }
        }
        Object::FontTable(_) => {}
    }
}

/// Recomputes the bounding boxes of paths, text and groups.
pub fn rebox(object: &mut Object, typeface: &Typeface, table: Option<&FontTable>) {
    match object {
        Object::Path(p) => p.bbox = path_bbox(p),
        Object::Text(t) => t.bbox = text_bbox(t, typeface, table),
        Object::Group(g) => {
            g.objects.iter_mut().for_each(|o| rebox(o, typeface, table));
            g.bbox = union(&g.objects).unwrap_or(g.bbox);
        }
        Object::Tagged(t) => {
            rebox(&mut t.object, typeface, table);
            t.bbox = t.object.bbox().unwrap_or(t.bbox);
        }
        Object::Opaque(o) => {
            let placed = images::layout(o.kind).and_then(|layout| {
                let m = images::matrix(&o.data, layout.matrix)?;
                Some(images::placed_bbox(
                    m,
                    images::natural_size(o.kind, &o.data)?,
                ))
            });
            o.bbox = placed.unwrap_or(o.bbox);
        }
        Object::FontTable(_) => {}
    }
}

/// The box of a text object as laid out.
pub fn text_bbox(t: &Text, typeface: &Typeface, table: Option<&FontTable>) -> Bbox {
    text::shape(t, typeface.fonts, table, typeface.system).bbox
}

/// The box around a path's points, control points included, widened by
/// half the line width.
pub fn path_bbox(p: &Path) -> Bbox {
    let half = i32::try_from(p.width / 2).unwrap_or(i32::MAX / 4);
    let points: Vec<Point> = p.elements.iter().flat_map(Element::points).collect();
    let Some(first) = points.first() else {
        return p.bbox;
    };
    let b = points
        .iter()
        .fold(Bbox::new(first.x, first.y, first.x, first.y), |b, q| {
            b.union(Bbox::new(q.x, q.y, q.x, q.y))
        });
    Bbox::new(b.x0 - half, b.y0 - half, b.x1 + half, b.y1 + half)
}

/// The box around all objects that have one.
pub fn union(objects: &[Object]) -> Option<Bbox> {
    objects.iter().filter_map(Object::bbox).reduce(Bbox::union)
}

/// The topmost object whose box contains `p`, grown by `slop`.
pub fn object_at(objects: &[Object], p: Point, slop: i32) -> Option<usize> {
    object_at_where(objects, p, slop, |_| true)
}

/// Like [`object_at`], considering only objects `keep` accepts.
pub fn object_at_where(
    objects: &[Object],
    p: Point,
    slop: i32,
    keep: impl Fn(&Object) -> bool,
) -> Option<usize> {
    objects.iter().rposition(|o| {
        selectable(o)
            && keep(o)
            && o.bbox().is_some_and(|b| {
                Bbox::new(b.x0 - slop, b.y0 - slop, b.x1 + slop, b.y1 + slop).contains(p)
            })
    })
}

/// Whether the user can select the object: not the font table, the
/// options object or the layer names.
pub fn selectable(o: &Object) -> bool {
    match o {
        Object::FontTable(_) => false,
        Object::Opaque(o) => o.kind != 11 && o.kind != crate::layers::NAMES_KIND,
        _ => true,
    }
}

/// Path elements for straight lines through `points`, closed if asked.
pub fn polyline(points: &[Point], closed: bool) -> Vec<Element> {
    let mut elements: Vec<Element> = points
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            if i == 0 {
                Element::Move(p)
            } else {
                Element::Line(p)
            }
        })
        .collect();
    if closed {
        elements.push(Element::Close);
    }
    elements
}

/// A smooth curve through `points` (Catmull-Rom as Bézier segments).
pub fn smooth(points: &[Point], closed: bool) -> Vec<Element> {
    let n = points.len();
    if n < 3 {
        return polyline(points, closed);
    }
    let at = |i: isize| -> Point {
        if closed {
            points[i.rem_euclid(n as isize) as usize]
        } else {
            points[i.clamp(0, n as isize - 1) as usize]
        }
    };
    let third = |a: Point, b: Point, c: Point, sign: i32| {
        Point::new(a.x + sign * (c.x - b.x) / 6, a.y + sign * (c.y - b.y) / 6)
    };
    let segments = if closed { n } else { n - 1 } as isize;
    let mut elements = vec![Element::Move(points[0])];
    for i in 0..segments {
        let (p0, p1, p2, p3) = (at(i - 1), at(i), at(i + 1), at(i + 2));
        elements.push(Element::Curve(
            third(p1, p0, p2, 1),
            third(p2, p1, p3, -1),
            p2,
        ));
    }
    if closed {
        elements.push(Element::Close);
    }
    elements
}

/// A closed rectangle with corners `a` and `b`.
pub fn rectangle(a: Point, b: Point) -> Vec<Element> {
    polyline(&[a, Point::new(b.x, a.y), b, Point::new(a.x, b.y)], true)
}

/// A closed ellipse inside the box with corners `a` and `b`.
pub fn ellipse(a: Point, b: Point) -> Vec<Element> {
    let (cx, cy) = (f64::from(a.x + b.x) / 2.0, f64::from(a.y + b.y) / 2.0);
    let (rx, ry) = (f64::from(b.x - a.x) / 2.0, f64::from(b.y - a.y) / 2.0);
    let p = |x: f64, y: f64| Point::new((cx + x).round() as i32, (cy + y).round() as i32);
    let (kx, ky) = (rx * KAPPA, ry * KAPPA);
    vec![
        Element::Move(p(rx, 0.0)),
        Element::Curve(p(rx, ky), p(kx, ry), p(0.0, ry)),
        Element::Curve(p(-kx, ry), p(-rx, ky), p(-rx, 0.0)),
        Element::Curve(p(-rx, -ky), p(-kx, -ry), p(0.0, -ry)),
        Element::Curve(p(kx, -ry), p(rx, -ky), p(rx, 0.0)),
        Element::Close,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::{Colour, Group, Transform};

    fn line(points: &[(i32, i32)], width: u32) -> Path {
        let points: Vec<Point> = points.iter().map(|&(x, y)| Point::new(x, y)).collect();
        Path {
            high: 0,
            bbox: Bbox::default(),
            fill: Colour::NONE,
            outline: Colour::BLACK,
            width,
            style: 0,
            dash: None,
            elements: polyline(&points, false),
        }
    }

    #[test]
    fn path_boxes_include_half_the_width() {
        let cases = [
            (line(&[(0, 0), (100, 50)], 0), Bbox::new(0, 0, 100, 50)),
            (line(&[(0, 0), (100, 50)], 20), Bbox::new(-10, -10, 110, 60)),
            (line(&[(5, 5)], 2), Bbox::new(4, 4, 6, 6)),
        ];
        for (path, want) in cases {
            assert_eq!(path_bbox(&path), want);
        }
    }

    #[test]
    fn translate_moves_everything_inside_groups() {
        let mut path = line(&[(0, 0), (10, 10)], 0);
        path.bbox = path_bbox(&path);
        let mut g = Object::Group(Group {
            high: 0,
            bbox: path.bbox,
            name: [b' '; 12],
            objects: vec![Object::Path(path)],
        });
        translate(&mut g, 5, -5);
        let Object::Group(g) = g else {
            unreachable!("still a group")
        };
        assert_eq!(g.bbox, Bbox::new(5, -5, 15, 5));
        let Object::Path(p) = &g.objects[0] else {
            unreachable!("still a path")
        };
        assert_eq!(p.elements[1], Element::Line(Point::new(15, 5)));
        assert_eq!(p.bbox, g.bbox);
    }

    #[test]
    fn translate_fixes_positions_inside_opaque_data() {
        let words = |w: &[i32]| -> Vec<u8> { w.iter().flat_map(|v| v.to_le_bytes()).collect() };
        let cases = [
            (
                13,
                words(&[1, 2, 3, 4, 100, 200, 9]),
                words(&[1, 2, 3, 4, 110, 220, 9]),
            ),
            (
                9,
                words(&[10, 24, 0, 0, 50, 60, 10, 24, 1, 1, 2, 2, 0]),
                words(&[10, 24, 10, 20, 60, 80, 10, 24, 11, 21, 12, 22, 0]),
            ),
            (5, words(&[1, 2]), words(&[1, 2])),
        ];
        for (kind, data, want) in cases {
            let mut o = Object::Opaque(Opaque {
                high: 0,
                kind,
                bbox: Bbox::default(),
                data,
            });
            translate(&mut o, 10, 20);
            let Object::Opaque(o) = o else {
                unreachable!("still opaque")
            };
            assert_eq!(o.data, want, "kind {kind}");
            assert_eq!(o.bbox, Bbox::new(10, 20, 10, 20));
        }
    }

    #[test]
    fn scaling_about_an_anchor() {
        let s = Scale {
            anchor: Point::new(100, 100),
            sx: 2.0,
            sy: 0.5,
        };
        let mut o = Object::Path(line(&[(100, 100), (150, 200)], 0));
        scale(&mut o, &s);
        let Object::Path(p) = o else {
            unreachable!("still a path")
        };
        assert_eq!(p.elements[1], Element::Line(Point::new(200, 150)));
    }

    #[test]
    fn rotation_and_mirroring_move_points_about_the_centre() {
        let c = Point::new(100, 100);
        let cases = [
            (
                Linear::rotation(c, 90.0),
                Point::new(200, 100),
                Point::new(100, 200),
            ),
            (
                Linear::rotation(c, -90.0),
                Point::new(200, 100),
                Point::new(100, 0),
            ),
            (
                Linear::rotation(c, 180.0),
                Point::new(150, 120),
                Point::new(50, 80),
            ),
            (
                Linear::mirror(c, true),
                Point::new(150, 120),
                Point::new(50, 120),
            ),
            (
                Linear::mirror(c, false),
                Point::new(150, 120),
                Point::new(150, 80),
            ),
        ];
        for (l, from, want) in cases {
            assert_eq!(l.point(from), want, "{l:?}");
        }
    }

    fn text_at(origin: Point, transform: Option<Transform>) -> Object {
        Object::Text(Text {
            high: 0,
            bbox: Bbox::default(),
            transform,
            font_flags: 0,
            colour: Colour::BLACK,
            background: Colour::WHITE,
            style: 0,
            size: (6400, 6400),
            origin,
            text: b"a".to_vec(),
        })
    }

    #[test]
    fn text_gets_a_matrix_with_the_offset_moved_to_the_origin() {
        let c = Point::new(0, 0);
        let quarter = Transform([0, 0x10000, -0x10000, 0, 0, 0]);
        let cases = [
            (
                None,
                Linear::rotation(c, 90.0),
                Point::new(0, 100),
                Some(quarter),
            ),
            (
                Some(quarter),
                Linear::rotation(c, -90.0),
                Point::new(0, -100),
                None,
            ),
            (
                Some(Transform([0x10000, 0, 0, 0x10000, 50, 0])),
                Linear::rotation(c, 180.0),
                Point::new(-150, 0),
                Some(Transform([-0x10000, 0, 0, -0x10000, 0, 0])),
            ),
            (
                None,
                Linear::mirror(c, true),
                Point::new(-100, 0),
                Some(Transform([-0x10000, 0, 0, 0x10000, 0, 0])),
            ),
        ];
        for (before, l, origin, transform) in cases {
            let mut o = text_at(Point::new(100, 0), before);
            linear(&mut o, &l);
            assert_eq!(o, text_at(origin, transform), "{before:?} {l:?}");
        }
    }

    #[test]
    fn four_quarter_turns_restore_text() {
        let start = text_at(Point::new(123, 456), None);
        let mut o = start.clone();
        let l = Linear::rotation(Point::new(10, 20), 90.0);
        (0..4).for_each(|_| linear(&mut o, &l));
        assert_eq!(o, start);
    }

    #[test]
    fn rotated_sprites_become_transformed_sprites() {
        let sprite = crate::images::tests::make_sprite(1, 2, &[vec![0, 1]], None, &[]);
        let mut o = Object::Opaque(Opaque {
            high: 0,
            kind: 5,
            bbox: Bbox::new(0, 0, 2048, 1024),
            data: sprite,
        });
        linear(&mut o, &Linear::rotation(Point::new(1024, 512), 90.0));
        let font = wimp::font::Font::spleen();
        let typeface = crate::render::Typeface {
            fonts: &crate::fonts::Fonts::none(),
            system: font.base(),
            pictures: &Default::default(),
        };
        rebox(&mut o, &typeface, None);
        let Object::Opaque(o) = o else {
            unreachable!("still opaque")
        };
        assert_eq!((o.kind, o.bbox), (13, Bbox::new(512, -512, 1536, 1536)));
    }

    #[test]
    fn hit_testing_prefers_the_topmost() {
        let boxed = |b: Bbox| {
            Object::Opaque(Opaque {
                high: 0,
                kind: 5,
                bbox: b,
                data: Vec::new(),
            })
        };
        let objects = vec![
            boxed(Bbox::new(0, 0, 100, 100)),
            boxed(Bbox::new(50, 50, 150, 150)),
            Object::Opaque(Opaque {
                high: 0,
                kind: 11,
                bbox: Bbox::new(0, 0, 1000, 1000),
                data: Vec::new(),
            }),
        ];
        let cases = [
            (Point::new(10, 10), 0, Some(0)),
            (Point::new(60, 60), 0, Some(1)),
            (Point::new(500, 500), 0, None),
            (Point::new(105, 50), 0, Some(1)),
            (Point::new(155, 50), 5, Some(1)),
        ];
        for (p, slop, want) in cases {
            assert_eq!(object_at(&objects, p, slop), want, "{p:?}");
        }
    }

    #[test]
    fn shapes_for_the_tools() {
        let (a, b) = (Point::new(0, 0), Point::new(100, 50));
        assert_eq!(rectangle(a, b).len(), 5);
        let e = ellipse(a, b);
        assert_eq!(e[0], Element::Move(Point::new(100, 25)));
        assert_eq!(e[1].points()[2], Point::new(50, 50));
        let points = [a, Point::new(60, 60), b];
        let open = smooth(&points, false);
        assert_eq!(open.len(), 3);
        assert_eq!(open[2].points()[2], b, "ends on the last point");
        let closed = smooth(&points, true);
        assert_eq!(closed.len(), 5);
        assert_eq!(closed[3].points()[2], a, "returns to the start");
    }
}
