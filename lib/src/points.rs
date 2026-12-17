// SPDX-License-Identifier: GPL-3.0-only
//! Editing the points of a path: moving anchors and control points,
//! adding and deleting points, turning segments into lines or curves.
//!
//! A point is addressed by its element and its slot in
//! [`Element::points`]; the last slot of a move, line or curve is its
//! anchor, the others are control points.

use crate::drawfile::{Element, Path, Point};

/// One point of a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PointRef {
    pub element: usize,
    pub slot: usize,
}

impl PointRef {
    /// The anchor of element `element`.
    pub fn anchor(p: &Path, element: usize) -> Option<PointRef> {
        let slots = p.elements.get(element)?.points().len();
        (slots > 0).then(|| PointRef {
            element,
            slot: slots - 1,
        })
    }

    /// Whether this is an anchor rather than a control point.
    pub fn is_anchor(&self, p: &Path) -> bool {
        p.elements
            .get(self.element)
            .is_some_and(|e| e.points().len() == self.slot + 1)
    }

    /// Where the point is.
    pub fn get(&self, p: &Path) -> Option<Point> {
        p.elements
            .get(self.element)?
            .points()
            .get(self.slot)
            .copied()
    }
}

/// Every point of the path, anchors and control points.
pub fn all(p: &Path) -> Vec<(PointRef, Point)> {
    p.elements
        .iter()
        .enumerate()
        .flat_map(|(element, e)| {
            e.points()
                .into_iter()
                .enumerate()
                .map(move |(slot, at)| (PointRef { element, slot }, at))
        })
        .collect()
}

fn set(p: &mut Path, r: PointRef, to: Point) {
    let Some(e) = p.elements.get_mut(r.element) else {
        return;
    };
    *e = match (*e, r.slot) {
        (Element::Move(_), 0) => Element::Move(to),
        (Element::Line(_), 0) => Element::Line(to),
        (Element::Curve(_, c2, end), 0) => Element::Curve(to, c2, end),
        (Element::Curve(c1, _, end), 1) => Element::Curve(c1, to, end),
        (Element::Curve(c1, c2, _), 2) => Element::Curve(c1, c2, to),
        (other, _) => other,
    };
}

/// Where the segment of element `i` starts: the previous anchor, or the
/// start of the sub-path after a close.
pub fn start_of(p: &Path, i: usize) -> Option<Point> {
    let mut start = None;
    let mut last = None;
    for e in p.elements.iter().take(i) {
        match e {
            Element::Move(q) => {
                start = Some(*q);
                last = Some(*q);
            }
            Element::Close => last = start,
            _ => last = e.points().last().copied(),
        }
    }
    last
}

/// Moves a point. An anchor takes the control points next to it along,
/// and so does any anchor at the same place, such as the start and end
/// of a closed shape.
pub fn move_point(p: &mut Path, r: PointRef, to: Point) {
    let Some(from) = r.get(p) else {
        return;
    };
    if !r.is_anchor(p) {
        set(p, r, to);
        return;
    }
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let shift = |q: Point| Point::new(q.x + dx, q.y + dy);
    let anchors: Vec<usize> = (0..p.elements.len())
        .filter(|&i| PointRef::anchor(p, i).and_then(|a| a.get(p)) == Some(from))
        .collect();
    for i in anchors {
        if let Element::Curve(c1, c2, end) = p.elements[i] {
            p.elements[i] = Element::Curve(c1, shift(c2), shift(end));
        } else {
            p.elements[i] = p.elements[i].map(shift);
        }
        if let Some(Element::Curve(c1, c2, end)) = p.elements.get(i + 1).copied() {
            p.elements[i + 1] = Element::Curve(shift(c1), c2, end);
        }
    }
}

/// Removes the anchor of element `i`, joining its neighbours. A move
/// hands its role to the next element. False when the sub-path would be
/// left with fewer than two points.
pub fn delete_point(p: &mut Path, i: usize) -> bool {
    let drawn = |e: &Element| matches!(e, Element::Line(_) | Element::Curve(..));
    let (first, last) = subpath(p, i);
    let count = p.elements[first..=last].iter().filter(|e| drawn(e)).count();
    if count < 2 {
        return false;
    }
    match p.elements[i] {
        Element::Move(_) => {
            let next = p.elements[i + 1].points().last().copied();
            p.elements.remove(i);
            if let Some(q) = next {
                p.elements[i] = Element::Move(q);
            }
        }
        Element::Line(_) | Element::Curve(..) => {
            p.elements.remove(i);
        }
        Element::Close => return false,
    }
    true
}

/// The element range of the sub-path holding element `i`.
fn subpath(p: &Path, i: usize) -> (usize, usize) {
    let first = p.elements[..=i]
        .iter()
        .rposition(|e| matches!(e, Element::Move(_)))
        .unwrap_or(0);
    let last = p.elements[i + 1..]
        .iter()
        .position(|e| matches!(e, Element::Move(_)))
        .map_or(p.elements.len() - 1, |n| i + n);
    (first, last)
}

/// Splits the segment of element `i` at parameter `t` (0 to 1), adding
/// an anchor there.
pub fn split(p: &mut Path, i: usize, t: f64) -> bool {
    let Some(start) = start_of(p, i) else {
        return false;
    };
    let (first, second) = match p.elements[i] {
        Element::Line(end) => {
            let mid = lerp(start, end, t);
            (Element::Line(mid), Element::Line(end))
        }
        Element::Curve(c1, c2, end) => {
            let (a, b) = split_curve([start, c1, c2, end], t);
            (
                Element::Curve(a[1], a[2], a[3]),
                Element::Curve(b[1], b[2], b[3]),
            )
        }
        Element::Move(_) | Element::Close => return false,
    };
    p.elements[i] = first;
    p.elements.insert(i + 1, second);
    true
}

/// Makes the segment of element `i` a straight line.
pub fn to_line(p: &mut Path, i: usize) -> bool {
    match p.elements[i] {
        Element::Curve(_, _, end) => {
            p.elements[i] = Element::Line(end);
            true
        }
        _ => false,
    }
}

/// Makes the segment of element `i` a curve, its control points at a
/// third and two thirds of the line.
pub fn to_curve(p: &mut Path, i: usize) -> bool {
    match (start_of(p, i), p.elements[i]) {
        (Some(start), Element::Line(end)) => {
            p.elements[i] = Element::Curve(
                lerp(start, end, 1.0 / 3.0),
                lerp(start, end, 2.0 / 3.0),
                end,
            );
            true
        }
        _ => false,
    }
}

/// The segment nearest to `at` within `reach` draw units: its element
/// and the parameter of the nearest point on it.
pub fn nearest_segment(p: &Path, at: Point, reach: f64) -> Option<(usize, f64)> {
    const STEPS: u32 = 32;
    let mut best: Option<(f64, usize, f64)> = None;
    for (i, e) in p.elements.iter().enumerate() {
        let Some(start) = start_of(p, i) else {
            continue;
        };
        let curve = match *e {
            Element::Line(end) => [
                start,
                lerp(start, end, 1.0 / 3.0),
                lerp(start, end, 2.0 / 3.0),
                end,
            ],
            Element::Curve(c1, c2, end) => [start, c1, c2, end],
            Element::Move(_) | Element::Close => continue,
        };
        for step in 1..STEPS {
            let t = f64::from(step) / f64::from(STEPS);
            let q = bezier(curve, t);
            let d = f64::from(q.x - at.x).hypot(f64::from(q.y - at.y));
            if d <= reach && best.is_none_or(|(b, ..)| d < b) {
                best = Some((d, i, t));
            }
        }
    }
    best.map(|(_, i, t)| (i, t))
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    let f = |u: i32, v: i32| (f64::from(u) + (f64::from(v) - f64::from(u)) * t).round() as i32;
    Point::new(f(a.x, b.x), f(a.y, b.y))
}

fn bezier(c: [Point; 4], t: f64) -> Point {
    let (a, b) = split_curve(c, t);
    debug_assert_eq!(a[3], b[0]);
    a[3]
}

/// De Casteljau: the two halves of a cubic Bézier split at `t`.
fn split_curve([p0, p1, p2, p3]: [Point; 4], t: f64) -> ([Point; 4], [Point; 4]) {
    let (a, b, c) = (lerp(p0, p1, t), lerp(p1, p2, t), lerp(p2, p3, t));
    let (d, e) = (lerp(a, b, t), lerp(b, c, t));
    let mid = lerp(d, e, t);
    ([p0, a, d, mid], [mid, e, c, p3])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::{Bbox, Colour};

    fn path(elements: Vec<Element>) -> Path {
        Path {
            high: 0,
            bbox: Bbox::default(),
            fill: Colour::NONE,
            outline: Colour::BLACK,
            width: 0,
            style: 0,
            dash: None,
            elements,
        }
    }

    fn pt(x: i32, y: i32) -> Point {
        Point::new(x, y)
    }

    /// A closed triangle: move, line, line back to the start, close.
    fn triangle() -> Path {
        path(vec![
            Element::Move(pt(0, 0)),
            Element::Line(pt(100, 0)),
            Element::Curve(pt(100, 50), pt(50, 100), pt(0, 100)),
            Element::Line(pt(0, 0)),
            Element::Close,
        ])
    }

    #[test]
    fn segments_start_at_the_previous_anchor() {
        let p = triangle();
        let cases = [
            (0, None),
            (1, Some(pt(0, 0))),
            (2, Some(pt(100, 0))),
            (3, Some(pt(0, 100))),
        ];
        for (i, want) in cases {
            assert_eq!(start_of(&p, i), want, "element {i}");
        }
    }

    #[test]
    fn moving_points() {
        let cases = [
            (
                "control point alone",
                PointRef {
                    element: 2,
                    slot: 0,
                },
                pt(110, 60),
                vec![Element::Curve(pt(110, 60), pt(50, 100), pt(0, 100))],
            ),
            (
                "anchor drags the next curve's first control point",
                PointRef {
                    element: 1,
                    slot: 0,
                },
                pt(110, 10),
                vec![
                    Element::Line(pt(110, 10)),
                    Element::Curve(pt(110, 60), pt(50, 100), pt(0, 100)),
                ],
            ),
            (
                "curve anchor drags its own second control point",
                PointRef {
                    element: 2,
                    slot: 2,
                },
                pt(10, 110),
                vec![Element::Curve(pt(100, 50), pt(60, 110), pt(10, 110))],
            ),
        ];
        for (why, r, to, want) in cases {
            let mut p = triangle();
            move_point(&mut p, r, to);
            for w in &want {
                assert!(p.elements.contains(w), "{why}: {:?}", p.elements);
            }
        }
    }

    #[test]
    fn closed_shapes_keep_start_and_end_together() {
        let mut p = triangle();
        move_point(
            &mut p,
            PointRef {
                element: 0,
                slot: 0,
            },
            pt(-5, -5),
        );
        assert_eq!(p.elements[0], Element::Move(pt(-5, -5)));
        assert_eq!(p.elements[3], Element::Line(pt(-5, -5)));
    }

    #[test]
    fn deleting_points() {
        let mut p = triangle();
        assert!(delete_point(&mut p, 1));
        assert_eq!(
            start_of(&p, 1),
            Some(pt(0, 0)),
            "curve now starts at the move"
        );
        assert!(
            delete_point(&mut p, 0),
            "the move hands over to the next anchor"
        );
        assert_eq!(p.elements[0], Element::Move(pt(0, 100)));
        assert!(!delete_point(&mut p, 1), "a single segment stays");
    }

    #[test]
    fn splitting_keeps_the_shape() {
        let mut p = triangle();
        assert!(split(&mut p, 1, 0.5));
        assert_eq!(p.elements[1], Element::Line(pt(50, 0)));
        assert_eq!(p.elements[2], Element::Line(pt(100, 0)));
        assert!(split(&mut p, 3, 0.5));
        let (Element::Curve(_, _, mid), Element::Curve(c1, _, end)) =
            (p.elements[3], p.elements[4])
        else {
            panic!("two curves: {:?}", p.elements)
        };
        assert_eq!((mid, end), (pt(69, 69), pt(0, 100)));
        assert_eq!(c1, pt(50, 88), "second half starts towards the old end");
        assert!(!split(&mut p, 0, 0.5), "a move has no segment");
    }

    #[test]
    fn lines_and_curves_convert() {
        let mut p = triangle();
        assert!(to_curve(&mut p, 1));
        assert_eq!(
            p.elements[1],
            Element::Curve(pt(33, 0), pt(67, 0), pt(100, 0))
        );
        assert!(to_line(&mut p, 2));
        assert_eq!(p.elements[2], Element::Line(pt(0, 100)));
        assert!(!to_line(&mut p, 0) && !to_curve(&mut p, 4));
    }

    #[test]
    fn finds_the_nearest_segment() {
        let p = triangle();
        let cases = [
            (pt(50, 3), 10.0, Some(1)),
            (pt(2, 50), 10.0, Some(3)),
            (pt(500, 500), 10.0, None),
        ];
        for (at, reach, want) in cases {
            assert_eq!(
                nearest_segment(&p, at, reach).map(|(i, _)| i),
                want,
                "{at:?}"
            );
        }
        let (_, t) = nearest_segment(&p, pt(25, 0), 5.0).expect("on the first line");
        assert!((t - 0.25).abs() < 0.04, "{t}");
    }

    #[test]
    fn lists_every_point() {
        let p = triangle();
        let points = all(&p);
        assert_eq!(points.len(), 6);
        assert!(PointRef::anchor(&p, 2).is_some_and(|r| r.is_anchor(&p) && r.slot == 2));
        assert_eq!(PointRef::anchor(&p, 4), None, "close has no point");
    }
}
