// SPDX-License-Identifier: GPL-3.0-only
//! Editing the points of one path: double-click a path with the Select
//! tool, then drag anchors and control points, Adjust-click on a segment
//! to add a point, Delete to remove the chosen one, Escape to finish.

use wimp::canvas::{Canvas, Rect};
use wimp::input::Button;
use wimp::palette::{BLACK, GREY4, WHITE};

use super::tools::Drag;
use super::{Action, Editor};
use crate::drawfile::{Element, Object, Path, Point};
use crate::edit;
use crate::points::{self, PointRef};

/// How close to a point or segment a click must be, in pixels.
const REACH_PX: i32 = 4;
const ANCHOR: i32 = 5;
const CONTROL: i32 = 4;
const CONTROL_LINE: u32 = 0x0088_88CC;

/// The path whose points are being edited and the chosen point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct PathEdit {
    pub(super) object: usize,
    pub(super) point: Option<PointRef>,
}

impl Editor {
    /// Starts editing the points of path `object`.
    pub(super) fn edit_path(&mut self, object: usize) -> Action {
        if !matches!(self.doc.drawing.objects.get(object), Some(Object::Path(_))) {
            return self.say("Only paths have points to edit");
        }
        self.selection = vec![object];
        self.editing = Some(PathEdit {
            object,
            point: None,
        });
        Action::Redraw
    }

    /// The path being edited, as currently shown.
    fn edited(&self) -> Option<Path> {
        let edit = self.editing?;
        match self.shown().objects.get(edit.object) {
            Some(Object::Path(p)) => Some(p.clone()),
            _ => None,
        }
    }

    /// A press while editing: picks or drags a point, adds one with Adjust
    /// on a segment, or ends editing.
    pub(super) fn edit_press(&mut self, x: i32, y: i32, button: Button) -> Option<Action> {
        let (edit, path) = (self.editing?, self.edited()?);
        if let Some(r) = self.point_near(&path, x, y) {
            self.editing = Some(PathEdit {
                point: Some(r),
                ..edit
            });
            if button == Button::Select {
                let from = r.get(&path)?;
                self.drag = Some(Drag::Point { r, from, to: from });
            }
            return Some(Action::Redraw);
        }
        let reach = f64::from(REACH_PX) / self.view.k();
        if button == Button::Adjust
            && let Some((element, t)) = points::nearest_segment(&path, self.to_draw(x, y), reach)
        {
            return Some(self.change_path(|p| {
                points::split(p, element, t)
                    .then(|| PointRef::anchor(p, element))
                    .flatten()
            }));
        }
        self.editing = None;
        None
    }

    fn point_near(&self, path: &Path, x: i32, y: i32) -> Option<PointRef> {
        points::all(path)
            .into_iter()
            .rev()
            .find(|(_, at)| {
                let (px, py) = self.to_window(*at);
                (px - x).abs() <= REACH_PX && (py - y).abs() <= REACH_PX
            })
            .map(|(r, _)| r)
    }

    /// Changes the edited path with `change`, which returns the point to
    /// choose afterwards, or `None` when it changed nothing.
    pub(super) fn change_path(
        &mut self,
        change: impl FnOnce(&mut Path) -> Option<PointRef>,
    ) -> Action {
        let Some(edit) = self.editing else {
            return self.say("No path is being edited");
        };
        let Some(Object::Path(before)) = self.doc.drawing.objects.get(edit.object) else {
            self.editing = None;
            return Action::Redraw;
        };
        let mut path = before.clone();
        let Some(chosen) = change(&mut path) else {
            return self.say("Not possible here");
        };
        path.bbox = edit::path_bbox(&path);
        self.doc
            .edit(|d| d.objects[edit.object] = Object::Path(path));
        self.editing = Some(PathEdit {
            point: Some(chosen),
            ..edit
        });
        Action::Redraw
    }

    /// The element of the chosen point, for commands on segments.
    pub(super) fn chosen_element(&self) -> Option<usize> {
        self.editing?.point.map(|r| r.element)
    }

    /// Commits a point drag.
    pub(super) fn drop_point(&mut self, r: PointRef, to: Point) -> Action {
        self.change_path(|p| {
            points::move_point(p, r, to);
            Some(r)
        })
    }

    /// Anchors, control points and their handles of the edited path.
    pub(super) fn draw_points(&self, canvas: &mut Canvas) {
        let (Some(edit), Some(path)) = (self.editing, self.edited()) else {
            return;
        };
        let clip = self.drawing_rect();
        for (i, e) in path.elements.iter().enumerate() {
            if let Element::Curve(c1, c2, end) = *e {
                let start = points::start_of(&path, i).unwrap_or(c1);
                self.line(canvas, start, c1, clip);
                self.line(canvas, c2, end, clip);
            }
        }
        for (r, at) in points::all(&path) {
            let (x, y) = self.to_window(at);
            let chosen = edit.point == Some(r);
            let (size, face) = match (r.is_anchor(&path), chosen) {
                (_, true) => (ANCHOR, BLACK),
                (true, false) => (ANCHOR, WHITE),
                (false, false) => (CONTROL, GREY4),
            };
            let square = Rect::new(x - size / 2, y - size / 2, size, size);
            if clip.contains(square.x, square.y) && clip.contains(square.right(), square.bottom()) {
                canvas.fill(square, face);
                canvas.frame(square, BLACK);
            }
        }
    }

    fn line(&self, canvas: &mut Canvas, a: Point, b: Point, clip: Rect) {
        let ((x0, y0), (x1, y1)) = (self.to_window(a), self.to_window(b));
        let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
        for s in 0..=steps {
            let (x, y) = (x0 + (x1 - x0) * s / steps, y0 + (y1 - y0) * s / steps);
            if clip.contains(x, y) {
                canvas.put(x, y, CONTROL_LINE);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, run_str, test_editor};
    use super::*;

    /// An editor with one triangle drawn with the closed lines tool,
    /// corners at window pixels (100,300), (300,300), (200,100).
    fn with_triangle() -> Editor {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Polygon\"");
        for (x, y) in [(100, 300), (300, 300)] {
            ed.handle(Input::Press {
                x,
                y,
                button: Button::Select,
            });
        }
        ed.handle(Input::Press {
            x: 200,
            y: 100,
            button: Button::Adjust,
        });
        run_str(&mut ed, "TOOL \"Select\"");
        ed
    }

    fn path(ed: &Editor) -> &Path {
        match &ed.doc.drawing.objects[0] {
            Object::Path(p) => p,
            o => panic!("not a path: {o:?}"),
        }
    }

    fn corners(ed: &Editor) -> Vec<(i32, i32)> {
        path(ed)
            .elements
            .iter()
            .filter_map(|e| e.points().last().map(|&p| ed.to_window(p)))
            .collect()
    }

    fn press(ed: &mut Editor, x: i32, y: i32, button: Button) -> Action {
        ed.handle(Input::Press { x, y, button })
    }

    fn double_click(ed: &mut Editor, x: i32, y: i32) {
        press(ed, x, y, Button::Select);
        ed.handle(Input::Release {
            button: Button::Select,
        });
        ed.handle(Input::Repeat { x, y, count: 2 });
    }

    #[test]
    fn double_click_edits_and_dragging_moves_a_corner() {
        let mut ed = with_triangle();
        double_click(&mut ed, 200, 250);
        assert!(ed.editing.is_some());
        press(&mut ed, 300, 300, Button::Select);
        ed.handle(Input::Motion { x: 320, y: 280 });
        ed.handle(Input::Release {
            button: Button::Select,
        });
        assert_eq!(corners(&ed), [(100, 300), (320, 280), (200, 100)]);
        assert!(ed.doc.undo());
        assert_eq!(corners(&ed), [(100, 300), (300, 300), (200, 100)]);
    }

    #[test]
    fn adjust_on_a_segment_adds_and_delete_removes() {
        let mut ed = with_triangle();
        double_click(&mut ed, 200, 250);
        press(&mut ed, 200, 300, Button::Adjust);
        assert_eq!(
            corners(&ed),
            [(100, 300), (200, 300), (300, 300), (200, 100)]
        );
        run_str(&mut ed, "DELETE");
        assert_eq!(corners(&ed), [(100, 300), (300, 300), (200, 100)]);
        assert!(ed.editing.is_some(), "still editing after deleting a point");
    }

    #[test]
    fn segments_turn_into_curves_and_back() {
        let mut ed = with_triangle();
        double_click(&mut ed, 200, 250);
        press(&mut ed, 300, 300, Button::Select);
        ed.handle(Input::Release {
            button: Button::Select,
        });
        run_str(&mut ed, "TOCURVE");
        assert!(matches!(path(&ed).elements[1], Element::Curve(..)));
        run_str(&mut ed, "TOLINE");
        assert!(matches!(path(&ed).elements[1], Element::Line(..)));
        run_str(&mut ed, "ADDPOINT");
        assert_eq!(corners(&ed).len(), 4);
    }

    #[test]
    fn clicking_elsewhere_or_escape_ends_editing() {
        let mut ed = with_triangle();
        double_click(&mut ed, 200, 250);
        press(&mut ed, 450, 400, Button::Select);
        assert!(ed.editing.is_none());
        double_click(&mut ed, 200, 250);
        run_str(&mut ed, "ESCAPE");
        assert!(ed.editing.is_none());
        assert_eq!(ed.selection, vec![0], "escape keeps the path selected");
    }

    #[test]
    fn draws_points_while_editing() {
        let mut ed = with_triangle();
        double_click(&mut ed, 200, 250);
        let mut px = vec![0u32; 640 * 480];
        let mut canvas = Canvas::new(&mut px, 640, 480);
        ed.draw(&mut canvas);
        assert_eq!(px[300 * 640 + 298], BLACK, "anchor frame at a corner");
        assert_eq!(px[300 * 640 + 300], WHITE, "anchor face");
    }
}
