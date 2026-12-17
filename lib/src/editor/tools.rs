// SPDX-License-Identifier: GPL-3.0-only
//! The toolbox and what the mouse does in the drawing area with each
//! tool: selecting, moving and scaling objects, entering lines, curves,
//! rectangles, ellipses and text.

use std::f64::consts::FRAC_PI_4;

use wimp::canvas::{Canvas, Rect};
use wimp::input::Button;
use wimp::keymap::{Key, Stroke};
use wimp::palette::{BLACK, GREY1, GREY2, GREY4, RED, WHITE};

use super::{Action, Editor, frame_marching};
use crate::drawfile::{Bbox, Drawing, Object, Point};
use crate::edit::{self, Linear, Scale};
use crate::points::{self, PointRef};
use crate::style;

/// Width of the toolbox at the left of the work area.
pub(super) const TOOLBOX_W: i32 = 34;
const BUTTON: i32 = 30;
/// Side of the scale handle (bottom right of a selection) and the rotate
/// handle (top right).
const HANDLE: i32 = 7;
/// Rotation snaps to this many degrees while the grid is locked.
const ANGLE_STEP: f64 = 15.0;
/// How close to an object a click must be, in pixels.
const SLOP_PX: f64 = 3.0;

/// The drawing tools.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tool {
    Select,
    Line,
    Polygon,
    Curve,
    ClosedCurve,
    Rectangle,
    Ellipse,
    Text,
}

const TOOLS: [Tool; 8] = [
    Tool::Line,
    Tool::Polygon,
    Tool::Curve,
    Tool::ClosedCurve,
    Tool::Rectangle,
    Tool::Ellipse,
    Tool::Text,
    Tool::Select,
];

/// A toolbox button: a tool, or Move, which starts a new sub-path of
/// the path being entered and leaves the tool as it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToolButton {
    Tool(Tool),
    Move,
}

/// The toolbox from top to bottom, in Draw's order.
const BUTTONS: [ToolButton; 9] = [
    ToolButton::Tool(Tool::Line),
    ToolButton::Tool(Tool::Polygon),
    ToolButton::Tool(Tool::Curve),
    ToolButton::Tool(Tool::ClosedCurve),
    ToolButton::Move,
    ToolButton::Tool(Tool::Rectangle),
    ToolButton::Tool(Tool::Ellipse),
    ToolButton::Tool(Tool::Text),
    ToolButton::Tool(Tool::Select),
];

const MOVE_ICON: &[&str] = &[
    "..........",
    "..........",
    "......X...",
    ".......X..",
    "XX.XX.XXXX",
    ".......X..",
    "......X...",
    "..........",
    "..........",
    "..........",
];

impl Tool {
    pub(super) fn by_name(name: &str) -> Option<Tool> {
        TOOLS
            .into_iter()
            .find(|t| t.name().eq_ignore_ascii_case(name))
    }

    pub(super) fn name(self) -> &'static str {
        match self {
            Tool::Select => "Select",
            Tool::Line => "Line",
            Tool::Polygon => "Polygon",
            Tool::Curve => "Curve",
            Tool::ClosedCurve => "ClosedCurve",
            Tool::Rectangle => "Rectangle",
            Tool::Ellipse => "Ellipse",
            Tool::Text => "Text",
        }
    }

    /// What the mouse does, for the status line.
    pub(super) fn hint(self) -> &'static str {
        match self {
            Tool::Select => "Select: pick/drag; Adjust: add/remove; handles: scale, rotate",
            Tool::Line | Tool::Polygon | Tool::Curve | Tool::ClosedCurve => {
                "Select adds points; Move starts a new part; Adjust/Return/double-click ends"
            }
            Tool::Rectangle | Tool::Ellipse => "Select one corner, then the opposite one",
            Tool::Text => "Select places the caret; type, then Return",
        }
    }

    fn icon(self) -> &'static [&'static str] {
        match self {
            Tool::Select => &[
                "X.........",
                "XX........",
                "XXX.......",
                "XXXX......",
                "XXXXX.....",
                "XXXXXX....",
                "XXXXXXX...",
                "XXXX......",
                "X..XX.....",
                "...XX.....",
            ],
            Tool::Line => &[
                ".........X",
                "........X.",
                ".......X..",
                "...X..X...",
                "..X.XX....",
                ".X........",
                "X.........",
                "..........",
                "..........",
                "..........",
            ],
            Tool::Polygon => &[
                "....XX....",
                "...X..X...",
                "..X....X..",
                ".X......X.",
                "X........X",
                "X........X",
                ".X......X.",
                "..XXXXXX..",
                "..........",
                "..........",
            ],
            Tool::Curve => &[
                "......XXX.",
                ".....X...X",
                "....X.....",
                "....X.....",
                "....X.....",
                ".....X....",
                "......X...",
                "X......X..",
                ".X....X...",
                "..XXXX....",
            ],
            Tool::ClosedCurve => &[
                "...XXXX...",
                "..X....X..",
                ".X......X.",
                "X........X",
                "X........X",
                "X........X",
                "X........X",
                ".X......X.",
                "..X....X..",
                "...XXXX...",
            ],
            Tool::Rectangle => &[
                "XXXXXXXXXX",
                "X........X",
                "X........X",
                "X........X",
                "X........X",
                "X........X",
                "X........X",
                "X........X",
                "XXXXXXXXXX",
                "..........",
            ],
            Tool::Ellipse => &[
                "..........",
                "...XXXX...",
                ".XX....XX.",
                "X........X",
                "X........X",
                "X........X",
                ".XX....XX.",
                "...XXXX...",
                "..........",
                "..........",
            ],
            Tool::Text => &[
                "....XX....",
                "....XX....",
                "...X..X...",
                "...X..X...",
                "..X....X..",
                "..XXXXXX..",
                ".X......X.",
                ".X......X.",
                "X........X",
                "..........",
            ],
        }
    }

    fn entering_points(self) -> bool {
        matches!(
            self,
            Tool::Line | Tool::Polygon | Tool::Curve | Tool::ClosedCurve
        )
    }
}

/// A mouse drag in progress.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Drag {
    /// Moving the selection.
    Move { from: Point, to: Point },
    /// Scaling the selection with its corner handle, grabbed at `from`;
    /// `anchor` stays put.
    Scale {
        anchor: Point,
        start: Bbox,
        from: Point,
        to: Point,
    },
    /// Rotating the selection about `centre` with its top right handle.
    Rotate {
        centre: Point,
        from: Point,
        to: Point,
    },
    /// Dragging one point of the path being edited.
    Point { r: PointRef, from: Point, to: Point },
    /// Dragging out a selection box.
    Band { from: Point, to: Point },
    /// Dragging a scroll bar's slider.
    Slider { vertical: bool, grab: i32 },
}

/// An object being entered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Pending {
    /// Fixed points and the one following the pointer; `breaks` are
    /// where moves start new sub-paths.
    Points {
        points: Vec<Point>,
        breaks: Vec<usize>,
        at: Point,
    },
    /// One corner fixed, the other following the pointer.
    Corners {
        from: Point,
        at: Point,
    },
    Text {
        origin: Point,
        text: Vec<u8>,
    },
}

/// `p` moved onto the nearest line from `from` at a multiple of 45
/// degrees, only the diagonals when `diagonal`. With a grid `step` it is
/// a whole number of steps from `from`.
pub(super) fn constrain(from: Point, p: Point, step: Option<f64>, diagonal: bool) -> Point {
    let (dx, dy) = (f64::from(p.x - from.x), f64::from(p.y - from.y));
    let on = |v: f64| step.map_or(v, |s| (v / s).round() * s).round() as i32;
    let octant = ((dy.atan2(dx) / FRAC_PI_4).round() as i32).rem_euclid(8);
    match octant {
        0 | 4 if !diagonal => Point::new(from.x + on(dx), from.y),
        2 | 6 if !diagonal => Point::new(from.x, from.y + on(dy)),
        _ => {
            let len = on((dx.abs() + dy.abs()) / 2.0);
            let sign = |v: f64| if v < 0.0 { -1 } else { 1 };
            Point::new(from.x + sign(dx) * len, from.y + sign(dy) * len)
        }
    }
}

/// `p` on the nearest multiple of `step`, if there is one.
pub(super) fn snap(p: Point, step: Option<f64>) -> Point {
    let Some(step) = step else {
        return p;
    };
    let on = |v: i32| ((f64::from(v) / step).round() * step).round() as i32;
    Point::new(on(p.x), on(p.y))
}

impl Editor {
    pub(super) fn set_tool(&mut self, tool: Tool) -> Action {
        self.carrying = None;
        self.finish_pending();
        self.tool = tool;
        self.editing = None;
        if tool != Tool::Select {
            self.selection.clear();
        }
        Action::Redraw
    }

    pub(super) fn toolbox_press(&mut self, _x: i32, y: i32) -> Action {
        let r = self.toolbox_rect();
        let i = (y - r.y - 2) / BUTTON;
        match usize::try_from(i).ok().and_then(|i| BUTTONS.get(i)) {
            Some(&ToolButton::Tool(tool)) => self.set_tool(tool),
            Some(ToolButton::Move) => self.path_move(),
            None => Action::None,
        }
    }

    /// Draw's Move: the next point starts a new sub-path of the path
    /// being entered, e.g. the hole in a shape. A path cannot start or
    /// end with a move.
    pub(super) fn path_move(&mut self) -> Action {
        let Some(Pending::Points { points, breaks, .. }) = &mut self.pending else {
            return self.say("Move works while entering lines or curves");
        };
        let start = breaks.last().copied().unwrap_or(0);
        if points.len() - start < 2 {
            return self.say("Draw at least one segment before a move");
        }
        breaks.push(points.len());
        Action::Redraw
    }

    pub(super) fn draw_toolbox(&self, canvas: &mut Canvas) {
        let r = self.toolbox_rect();
        canvas.fill(r, GREY1);
        canvas.fill(Rect::new(r.right() - 1, r.y, 1, r.h), GREY4);
        for (i, button) in BUTTONS.into_iter().enumerate() {
            let b = Rect::new(r.x + 2, r.y + 2 + i as i32 * BUTTON, BUTTON - 2, BUTTON - 2);
            if b.bottom() > r.bottom() {
                break;
            }
            let chosen = button == ToolButton::Tool(self.tool);
            let (face, ink) = if chosen {
                (GREY4, WHITE)
            } else {
                (GREY2, BLACK)
            };
            canvas.fill(b, face);
            canvas.bevel(
                b,
                if chosen { BLACK } else { WHITE },
                if chosen { WHITE } else { BLACK },
            );
            let icon = match button {
                ToolButton::Tool(tool) => tool.icon(),
                ToolButton::Move => MOVE_ICON,
            };
            draw_icon(canvas, b, icon, ink);
        }
    }

    /// The draw point under the pointer, on the grid when it is locked.
    fn point_at(&self, x: i32, y: i32) -> Point {
        snap(self.to_draw(x, y), self.snap_step())
    }

    /// Where a point goes for the pointer at draw point `p`: on the grid
    /// when it is locked, and with Shift held at a multiple of 45 degrees
    /// from the point before (rectangles and ellipses: square).
    pub(super) fn aimed(&self, p: Point) -> Point {
        let step = self.snap_step();
        match self.anchor().filter(|_| self.shift) {
            Some((from, square)) => constrain(from, p, step, square),
            None => snap(p, step),
        }
    }

    /// The point Shift keeps angles from, and whether only diagonals go.
    fn anchor(&self) -> Option<(Point, bool)> {
        match (&self.drag, &self.pending) {
            (Some(Drag::Move { from, .. } | Drag::Point { from, .. }), _) => Some((*from, false)),
            (None, Some(Pending::Points { points, .. })) => points.last().map(|&p| (p, false)),
            (None, Some(Pending::Corners { from, .. })) => Some((*from, true)),
            _ => None,
        }
    }

    /// The step points snap to; `None` while the grid is not locked.
    pub(super) fn snap_step(&self) -> Option<f64> {
        self.options.grid_locked.then(|| self.grid_snap())
    }

    pub(super) fn drawing_press(&mut self, x: i32, y: i32, button: Button) -> Action {
        if self.carrying.is_some() {
            return self.place(button);
        }
        let p = self.aimed(self.to_draw(x, y));
        match self.tool {
            Tool::Select => match self.edit_press(x, y, button) {
                Some(action) => action,
                None => self.select_press(x, y, button),
            },
            tool if tool.entering_points() => match (&mut self.pending, button) {
                (Some(Pending::Points { points, at, .. }), Button::Select) => {
                    points.push(p);
                    *at = p;
                    Action::Redraw
                }
                (Some(Pending::Points { points, .. }), _) => {
                    points.push(p);
                    self.finish_pending()
                }
                (_, Button::Select) => {
                    self.pending = Some(Pending::Points {
                        points: vec![p],
                        breaks: Vec::new(),
                        at: p,
                    });
                    Action::Redraw
                }
                _ => Action::None,
            },
            Tool::Rectangle | Tool::Ellipse => match &self.pending {
                Some(Pending::Corners { .. }) => {
                    self.set_pending_point(p);
                    self.finish_pending()
                }
                _ => {
                    self.pending = Some(Pending::Corners { from: p, at: p });
                    Action::Redraw
                }
            },
            _ => {
                self.finish_pending();
                self.pending = Some(Pending::Text {
                    origin: p,
                    text: Vec::new(),
                });
                Action::Redraw
            }
        }
    }

    fn select_press(&mut self, x: i32, y: i32, button: Button) -> Action {
        let p = self.to_draw(x, y);
        if let Some(b) = self.selection_box()
            && button == Button::Select
            && self.rotate_handle(b).contains(x, y)
        {
            let centre = Point::new((b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2);
            self.drag = Some(Drag::Rotate {
                centre,
                from: p,
                to: p,
            });
            return Action::None;
        }
        if let Some(b) = self.selection_box()
            && button == Button::Select
            && self.scale_handle(b).contains(x, y)
        {
            self.drag = Some(Drag::Scale {
                anchor: Point::new(b.x0, b.y1),
                start: b,
                from: p,
                to: p,
            });
            return Action::None;
        }
        let slop = (SLOP_PX / self.view.k()).round() as i32;
        let hit = edit::object_at_where(&self.doc.drawing.objects, p, slop, |o| self.pickable(o));
        match (hit, button) {
            (Some(i), Button::Adjust) => {
                match self.selection.iter().position(|&s| s == i) {
                    Some(at) => {
                        self.selection.remove(at);
                    }
                    None => self.selection.push(i),
                }
                Action::Redraw
            }
            (Some(i), _) => {
                if !self.selection.contains(&i) {
                    self.selection = vec![i];
                }
                let from = self.point_at(x, y);
                self.drag = Some(Drag::Move { from, to: from });
                Action::Redraw
            }
            (None, button) => {
                if button == Button::Select {
                    self.selection.clear();
                }
                self.drag = Some(Drag::Band { from: p, to: p });
                Action::Redraw
            }
        }
    }

    pub(super) fn pointer_moved(&mut self, x: i32, y: i32) -> Action {
        let p = self.to_draw(x, y);
        let aimed = self.aimed(p);
        if let (None, Some(carry)) = (&self.drag, &mut self.carrying) {
            carry.at = aimed;
            return Action::Redraw;
        }
        match &mut self.drag {
            Some(Drag::Move { to, .. } | Drag::Point { to, .. }) => *to = aimed,
            Some(Drag::Scale { to, .. } | Drag::Rotate { to, .. } | Drag::Band { to, .. }) => {
                *to = p;
            }
            Some(Drag::Slider { .. }) | None => self.set_pending_point(aimed),
        }
        Action::Redraw
    }

    fn set_pending_point(&mut self, p: Point) {
        if let Some(Pending::Points { at, .. } | Pending::Corners { at, .. }) = &mut self.pending {
            *at = p;
        }
    }

    pub(super) fn release(&mut self) -> Action {
        let Some(drag) = self.drag.take() else {
            return Action::None;
        };
        match drag {
            Drag::Move { from, to } if from != to => {
                let (dx, dy) = (to.x - from.x, to.y - from.y);
                let selected = self.selection.clone();
                self.doc.edit(|d| {
                    for &i in &selected {
                        edit::translate(&mut d.objects[i], dx, dy);
                    }
                });
            }
            Drag::Scale {
                anchor,
                start,
                from,
                to,
            } => {
                let s = scaling(anchor, start, from, to);
                let selected = self.selection.clone();
                let config = std::rc::Rc::clone(&self.config);
                self.doc.edit(|d| scale_objects(d, &selected, &s, &config));
            }
            Drag::Rotate { centre, from, to } => {
                let degrees = self.angle(centre, from, to);
                return self.rotate_selection(centre, degrees);
            }
            Drag::Band { from, to } => {
                let band = Bbox::new(
                    from.x.min(to.x),
                    from.y.min(to.y),
                    from.x.max(to.x),
                    from.y.max(to.y),
                );
                let inside = self
                    .doc
                    .drawing
                    .objects
                    .iter()
                    .enumerate()
                    .filter(|(_, o)| {
                        self.pickable(o)
                            && o.bbox().is_some_and(|b| {
                                band.contains(Point::new(b.x0, b.y0))
                                    && band.contains(Point::new(b.x1, b.y1))
                            })
                    });
                let found: Vec<usize> = inside.map(|(i, _)| i).collect();
                for i in found {
                    if !self.selection.contains(&i) {
                        self.selection.push(i);
                    }
                }
            }
            Drag::Point { r, from, to } if from != to => return self.drop_point(r, to),
            Drag::Move { .. } | Drag::Point { .. } | Drag::Slider { .. } => return Action::None,
        }
        Action::Redraw
    }

    /// A double click ends lines and curves, and on a path with the
    /// Select tool starts editing its points.
    pub(super) fn repeat(&mut self, x: i32, y: i32, count: u8) -> Action {
        let on_drawing = self.tool == Tool::Select && self.drawing_rect().contains(x, y);
        match (&mut self.pending, count) {
            (Some(Pending::Points { points, .. }), 2) => {
                points.dedup();
                self.finish_pending()
            }
            (None, 2) if on_drawing => {
                let slop = (SLOP_PX / self.view.k()).round() as i32;
                let objects = &self.doc.drawing.objects;
                match edit::object_at_where(objects, self.to_draw(x, y), slop, |o| self.pickable(o))
                {
                    Some(i) if matches!(objects[i], Object::Path(_)) => {
                        self.drag = None;
                        self.edit_path(i)
                    }
                    _ => Action::None,
                }
            }
            _ => Action::None,
        }
    }

    /// Keys while entering: text typing, Return ends, Escape abandons.
    pub(super) fn pending_key(&mut self, stroke: Stroke) -> Option<Action> {
        let plain = !stroke.ctrl;
        match (&mut self.pending, stroke.key) {
            (Some(_), Key::Escape) => {
                self.pending = None;
                Some(Action::Redraw)
            }
            (Some(Pending::Text { text, .. }), Key::Backspace) if plain => {
                text.pop();
                Some(Action::Redraw)
            }
            (Some(Pending::Text { .. } | Pending::Points { .. }), Key::Return) if plain => {
                Some(self.finish_pending())
            }
            _ => None,
        }
    }

    pub(super) fn pending_char(&mut self, c: char) -> Action {
        match (&mut self.pending, u8::try_from(u32::from(c))) {
            (Some(Pending::Text { text, .. }), Ok(latin1)) => {
                text.push(latin1);
                Action::Redraw
            }
            _ => Action::None,
        }
    }

    /// The object being entered as it would be added now.
    pub(super) fn pending_object(&self) -> Option<Object> {
        let style = &self.style;
        Some(match self.pending.as_ref()? {
            Pending::Points { points, breaks, at } => {
                let mut all = points.clone();
                if all.last() != Some(at) {
                    all.push(*at);
                }
                let starts = std::iter::once(0).chain(breaks.iter().copied());
                let ends = breaks.iter().copied().chain(std::iter::once(all.len()));
                let elements = starts
                    .zip(ends)
                    .map(|(a, b)| &all[a..b])
                    .filter(|part| part.len() > 1)
                    .flat_map(|part| match self.tool {
                        Tool::Polygon => edit::polyline(part, true),
                        Tool::Curve => edit::smooth(part, false),
                        Tool::ClosedCurve => edit::smooth(part, true),
                        _ => edit::polyline(part, false),
                    })
                    .collect();
                Object::Path(style.path(elements))
            }
            Pending::Corners { from, at } => {
                let (a, b) = (
                    Point::new(from.x.min(at.x), from.y.min(at.y)),
                    Point::new(from.x.max(at.x), from.y.max(at.y)),
                );
                let elements = if self.tool == Tool::Ellipse {
                    edit::ellipse(a, b)
                } else {
                    edit::rectangle(a, b)
                };
                Object::Path(style.path(elements))
            }
            Pending::Text { origin, text } => {
                let number = self
                    .doc
                    .drawing
                    .fonts()
                    .and_then(|t| t.0.iter().find(|(_, n)| *n == style.font))
                    .map_or(0, |(n, _)| *n);
                let mut o = Object::Text(style.text(text.clone(), *origin, number));
                edit::rebox(&mut o, &self.config.typeface(), self.doc.drawing.fonts());
                o
            }
        })
    }

    /// Adds the object being entered to the drawing and selects it.
    pub(super) fn finish_pending(&mut self) -> Action {
        let Some(pending) = self.pending.take() else {
            return Action::None;
        };
        let degenerate = match &pending {
            Pending::Points { points, at, .. } => points.len() < 2 && points.first() == Some(at),
            Pending::Corners { from, at } => from.x == at.x || from.y == at.y,
            Pending::Text { text, .. } => text.is_empty(),
        };
        if degenerate {
            return Action::Redraw;
        }
        let pending = match pending {
            Pending::Points {
                points, mut breaks, ..
            } => {
                let at = *points.last().expect("not degenerate");
                breaks.retain(|&b| b < points.len());
                Pending::Points { points, breaks, at }
            }
            other => other,
        };
        let font = self.style.font.clone();
        let is_text = matches!(pending, Pending::Text { .. });
        self.pending = Some(pending);
        let object = self.pending_object();
        self.pending = None;
        let Some(mut object) = object else {
            return Action::Redraw;
        };
        let config = std::rc::Rc::clone(&self.config);
        let layer = self.layers.current;
        self.doc.edit(|d| {
            if is_text {
                let number = style::font_number(d, &font);
                style::change_object(&mut object, &style::Change::Font(font), number);
                edit::rebox(&mut object, &config.typeface(), d.fonts());
            }
            object.set_layer(layer);
            d.objects.push(object);
        });
        Action::Redraw
    }

    /// Whether a drag changes how objects look while it lasts.
    pub(super) fn drag_moves_objects(&self) -> bool {
        matches!(
            self.drag,
            Some(Drag::Move { .. } | Drag::Scale { .. } | Drag::Rotate { .. } | Drag::Point { .. })
        )
    }

    /// Applies a move or scale in progress to `d`.
    pub(super) fn apply_drag(&self, d: &mut Drawing) {
        match self.drag {
            Some(Drag::Move { from, to }) => {
                for &i in &self.selection {
                    edit::translate(&mut d.objects[i], to.x - from.x, to.y - from.y);
                }
            }
            Some(Drag::Scale {
                anchor,
                start,
                from,
                to,
            }) => {
                let s = scaling(anchor, start, from, to);
                scale_objects(d, &self.selection, &s, &self.config);
            }
            Some(Drag::Rotate { centre, from, to }) => {
                let l = Linear::rotation(centre, self.angle(centre, from, to));
                linear_objects(d, &self.selection, &l, &self.config);
            }
            Some(Drag::Point { r, to, .. }) => {
                let edited = self.editing.map(|e| e.object);
                if let Some(Object::Path(p)) = edited.and_then(|i| d.objects.get_mut(i)) {
                    points::move_point(p, r, to);
                    p.bbox = edit::path_bbox(p);
                }
            }
            _ => {}
        }
    }

    /// The angle in degrees the pointer turned about `centre`, in steps
    /// while the grid is locked.
    pub(super) fn angle(&self, centre: Point, from: Point, to: Point) -> f64 {
        let at = |p: Point| f64::from(p.y - centre.y).atan2(f64::from(p.x - centre.x));
        let degrees = (at(to) - at(from)).to_degrees();
        let degrees = (degrees + 540.0).rem_euclid(360.0) - 180.0;
        if self.options.grid_locked {
            (degrees / ANGLE_STEP).round() * ANGLE_STEP
        } else {
            degrees
        }
    }

    /// Rotates the selection by `degrees` about `centre`.
    pub(super) fn rotate_selection(&mut self, centre: Point, degrees: f64) -> Action {
        if self.selection.is_empty() {
            return self.say("Nothing selected");
        }
        if degrees.rem_euclid(360.0) == 0.0 {
            return Action::Redraw;
        }
        let l = Linear::rotation(centre, degrees);
        self.transform_selection(&l)
    }

    /// Rotates or mirrors the selection with `l`.
    pub(super) fn transform_selection(&mut self, l: &Linear) -> Action {
        let selected = self.selection.clone();
        let config = std::rc::Rc::clone(&self.config);
        self.doc.edit(|d| linear_objects(d, &selected, l, &config));
        Action::Redraw
    }

    /// What a rotation in progress has turned so far, for the status line.
    pub(super) fn drag_status(&self) -> Option<String> {
        match self.drag {
            Some(Drag::Rotate { centre, from, to }) => Some(format!(
                "Rotate by {:.1} degrees",
                self.angle(centre, from, to)
            )),
            _ => None,
        }
    }

    /// The box around the selection, as currently shown.
    pub(super) fn selection_box(&self) -> Option<Bbox> {
        let shown = self.shown();
        self.selection
            .iter()
            .filter_map(|&i| shown.objects.get(i).and_then(Object::bbox))
            .reduce(Bbox::union)
    }

    fn scale_handle(&self, b: Bbox) -> Rect {
        let r = self.window_box(b);
        Rect::new(r.right() - HANDLE, r.bottom() - HANDLE, HANDLE, HANDLE)
    }

    fn rotate_handle(&self, b: Bbox) -> Rect {
        let r = self.window_box(b);
        Rect::new(r.right() - HANDLE, r.y, HANDLE, HANDLE)
    }

    /// Selection boxes, the handles, the band and the text caret.
    pub(super) fn draw_overlays(&self, canvas: &mut Canvas) {
        let clip = self.drawing_rect();
        if self.editing.is_some() {
            self.draw_points(canvas);
        } else if let Some(b) = self.selection_box() {
            frame_marching(canvas, self.window_box(b), clip);
            let (scale, rotate) = (self.scale_handle(b), self.rotate_handle(b));
            if clip.contains(scale.x, scale.y) {
                canvas.fill(scale, BLACK);
                canvas.frame(scale, WHITE);
            }
            if clip.contains(rotate.x, rotate.y) {
                canvas.fill(rotate, WHITE);
                canvas.frame(rotate, BLACK);
            }
        }
        if let Some(Drag::Band { from, to }) = self.drag {
            let band = Bbox::new(
                from.x.min(to.x),
                from.y.min(to.y),
                from.x.max(to.x),
                from.y.max(to.y),
            );
            frame_marching(canvas, self.window_box(band), clip);
        }
        if let (Some(Pending::Text { .. }), Some(Object::Text(t))) =
            (&self.pending, self.pending_object())
        {
            let x = if t.text.is_empty() {
                t.origin.x
            } else {
                t.bbox.x1
            };
            let size = t.size.1 as i32;
            let r = self.window_box(Bbox::new(
                x,
                t.origin.y - size / 4,
                x,
                t.origin.y + size * 3 / 4,
            ));
            canvas.fill(Rect::new(r.x, r.y, 2, r.h), RED);
        }
    }
}

/// The scaling that moves the bottom right corner of `start` with the
/// pointer from `from` to `to`, keeping `anchor` (its top left).
fn scaling(anchor: Point, start: Bbox, from: Point, to: Point) -> Scale {
    let ratio = |new: i32, old: i32| {
        if old == 0 {
            1.0
        } else {
            (f64::from(new) / f64::from(old)).max(0.01)
        }
    };
    Scale {
        anchor,
        sx: ratio(start.x1 + to.x - from.x - anchor.x, start.x1 - anchor.x),
        sy: ratio(anchor.y - start.y0 - (to.y - from.y), anchor.y - start.y0),
    }
}

fn scale_objects(d: &mut Drawing, selected: &[usize], s: &Scale, config: &crate::config::Config) {
    let table = d.fonts().cloned();
    for &i in selected {
        edit::scale(&mut d.objects[i], s);
        edit::rebox(&mut d.objects[i], &config.typeface(), table.as_ref());
    }
}

fn linear_objects(d: &mut Drawing, selected: &[usize], l: &Linear, config: &crate::config::Config) {
    let table = d.fonts().cloned();
    for &i in selected {
        edit::linear(&mut d.objects[i], l);
        edit::rebox(&mut d.objects[i], &config.typeface(), table.as_ref());
    }
}

fn draw_icon(canvas: &mut Canvas, r: Rect, icon: &[&str], ink: u32) {
    let (w, h) = (icon[0].len() as i32 * 2, icon.len() as i32 * 2);
    let (x0, y0) = (r.x + (r.w - w) / 2, r.y + (r.h - h) / 2);
    for (dy, row) in icon.iter().enumerate() {
        for (dx, _) in row.bytes().enumerate().filter(|(_, b)| *b == b'X') {
            canvas.fill(Rect::new(x0 + dx as i32 * 2, y0 + dy as i32 * 2, 2, 2), ink);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, run_str, test_editor};
    use super::*;
    use crate::drawfile::Element;

    fn press(ed: &mut Editor, (x, y): (i32, i32), button: Button) -> Action {
        ed.handle(Input::Press { x, y, button })
    }

    fn drag(ed: &mut Editor, from: (i32, i32), to: (i32, i32)) {
        press(ed, from, Button::Select);
        ed.handle(Input::Motion { x: to.0, y: to.1 });
        ed.handle(Input::Release {
            button: Button::Select,
        });
    }

    fn paths(ed: &Editor) -> Vec<&crate::drawfile::Path> {
        ed.doc
            .drawing
            .objects
            .iter()
            .filter_map(|o| match o {
                Object::Path(p) => Some(p),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn rectangles_take_two_clicks() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Rectangle\"");
        press(&mut ed, (100, 100), Button::Select);
        ed.handle(Input::Motion { x: 200, y: 150 });
        assert!(ed.doc.drawing.objects.is_empty(), "not yet added");
        press(&mut ed, (200, 150), Button::Select);
        let p = paths(&ed);
        assert_eq!(p.len(), 1);
        let b = ed.window_box(p[0].bbox);
        assert_eq!((b.x, b.y, b.w, b.h), (100, 100, 100, 50));
    }

    #[test]
    fn lines_end_with_adjust_return_or_double_click() {
        let finishes: [fn(&mut Editor); 3] = [
            |ed| {
                press(ed, (200, 200), Button::Adjust);
            },
            |ed| {
                press(ed, (200, 200), Button::Select);
                ed.handle(Input::Key(Stroke::plain(Key::Return)));
            },
            |ed| {
                press(ed, (200, 200), Button::Select);
                ed.handle(Input::Repeat {
                    x: 200,
                    y: 200,
                    count: 2,
                });
            },
        ];
        for (i, finish) in finishes.into_iter().enumerate() {
            let mut ed = test_editor();
            run_str(&mut ed, "TOOL \"Line\"");
            press(&mut ed, (100, 100), Button::Select);
            press(&mut ed, (150, 120), Button::Select);
            finish(&mut ed);
            let p = paths(&ed);
            assert_eq!(p.len(), 1, "finish {i}");
            assert_eq!(p[0].elements.len(), 3, "finish {i}: {:?}", p[0].elements);
        }
    }

    #[test]
    fn escape_abandons_entry() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Curve\"");
        press(&mut ed, (100, 100), Button::Select);
        press(&mut ed, (150, 120), Button::Select);
        ed.handle(Input::Key(Stroke::plain(Key::Escape)));
        assert!(ed.pending.is_none());
        assert!(ed.doc.drawing.objects.is_empty());
    }

    #[test]
    fn select_move_and_scale() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Rectangle\"");
        press(&mut ed, (100, 100), Button::Select);
        press(&mut ed, (200, 150), Button::Select);
        run_str(&mut ed, "TOOL \"Select\"");
        drag(&mut ed, (150, 125), (170, 135));
        assert_eq!(ed.selection, vec![0]);
        let b = ed.window_box(paths(&ed)[0].bbox);
        assert_eq!((b.x, b.y, b.w, b.h), (120, 110, 100, 50), "moved");
        drag(
            &mut ed,
            (b.right() - 2, b.bottom() - 2),
            (b.right() + 98, b.bottom() + 48),
        );
        let b = ed.window_box(paths(&ed)[0].bbox);
        assert_eq!((b.x, b.y, b.w, b.h), (120, 110, 200, 100), "scaled");
        assert!(ed.doc.undo());
        assert!(ed.doc.undo());
        let b = ed.window_box(paths(&ed)[0].bbox);
        assert_eq!((b.x, b.y), (100, 100), "undone");
    }

    #[test]
    fn the_top_right_handle_rotates() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Rectangle\"");
        press(&mut ed, (100, 100), Button::Select);
        press(&mut ed, (200, 150), Button::Select);
        run_str(&mut ed, "TOOL \"Select\"");
        press(&mut ed, (150, 125), Button::Select);
        ed.handle(Input::Release {
            button: Button::Select,
        });
        let b = ed.window_box(paths(&ed)[0].bbox);
        let (cx, cy) = (b.x + b.w / 2, b.y + b.h / 2);
        let handle = (b.right() - 2, b.y + 2);
        press(&mut ed, handle, Button::Select);
        let quarter_turn = (cx - (handle.1 - cy), cy + (handle.0 - cx));
        ed.handle(Input::Motion {
            x: quarter_turn.0,
            y: quarter_turn.1,
        });
        assert!(ed.drag_status().is_some_and(|s| s.starts_with("Rotate by")));
        ed.handle(Input::Release {
            button: Button::Select,
        });
        let r = ed.window_box(paths(&ed)[0].bbox);
        assert!((r.w - 50).abs() <= 2 && (r.h - 100).abs() <= 2, "{r:?}");
        assert!((r.x + r.w / 2 - cx).abs() <= 1 && (r.y + r.h / 2 - cy).abs() <= 1);
    }

    #[test]
    fn angles_snap_while_the_grid_is_locked() {
        let mut ed = test_editor();
        let c = Point::new(0, 0);
        let (from, to) = (Point::new(100, 0), Point::new(100, 40));
        let free = ed.angle(c, from, to);
        assert!((free - 21.8).abs() < 0.1, "{free}");
        run_str(&mut ed, "GRIDLOCK");
        assert_eq!(ed.angle(c, from, to), 15.0);
        assert_eq!(ed.angle(c, Point::new(0, -100), Point::new(0, 100)), -180.0);
    }

    #[test]
    fn band_and_adjust_selection() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Ellipse\"");
        for (a, b) in [
            ((100, 100), (150, 150)),
            ((200, 100), (250, 150)),
            ((300, 100), (350, 150)),
        ] {
            press(&mut ed, a, Button::Select);
            press(&mut ed, b, Button::Select);
        }
        run_str(&mut ed, "TOOL \"Select\"");
        drag(&mut ed, (90, 90), (260, 160));
        assert_eq!(ed.selection, vec![0, 1]);
        press(&mut ed, (125, 125), Button::Adjust);
        assert_eq!(ed.selection, vec![1]);
        press(&mut ed, (325, 125), Button::Adjust);
        assert_eq!(ed.selection, vec![1, 2]);
        press(&mut ed, (400, 300), Button::Select);
        assert!(ed.selection.is_empty());
    }

    #[test]
    fn text_is_typed_and_gets_a_font() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Text\"");
        press(&mut ed, (100, 200), Button::Select);
        "Hix".chars().for_each(|c| {
            ed.handle(Input::Char(c));
        });
        ed.handle(Input::Key(Stroke::plain(Key::Backspace)));
        ed.handle(Input::Key(Stroke::plain(Key::Return)));
        let texts: Vec<_> = ed
            .doc
            .drawing
            .objects
            .iter()
            .filter_map(|o| match o {
                Object::Text(t) => Some(t),
                _ => None,
            })
            .collect();
        assert_eq!(texts.len(), 1);
        assert_eq!(texts[0].string(), "Hi");
        let fonts = ed.doc.drawing.fonts().expect("font table added");
        assert_eq!(fonts.name(texts[0].font()), Some("Homerton.Medium"));
        assert!(texts[0].bbox.x1 > texts[0].bbox.x0);
    }

    #[test]
    fn shift_keeps_to_45_degrees() {
        let o = Point::new(1000, 1000);
        let cases = [
            ((5000, 1300), None, false, (5000, 1000)),
            ((1200, -3000), None, false, (1000, -3000)),
            ((4000, 3600), None, false, (3800, 3800)),
            ((-2000, 4200), None, false, (-2100, 4100)),
            ((5000, 1300), None, true, (3150, 3150)),
            ((5100, 1300), Some(1000.0), false, (5000, 1000)),
            ((4000, 3600), Some(1000.0), false, (4000, 4000)),
        ];
        for ((x, y), step, diagonal, (wx, wy)) in cases {
            let got = constrain(o, Point::new(x, y), step, diagonal);
            assert_eq!(got, Point::new(wx, wy), "({x}, {y}) {step:?} {diagonal}");
        }
    }

    #[test]
    fn shift_while_entering_a_line() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Line\"");
        press(&mut ed, (100, 100), Button::Select);
        ed.handle(Input::Motion { x: 200, y: 110 });
        ed.set_shift(true);
        press(&mut ed, (200, 110), Button::Adjust);
        let p = paths(&ed);
        let points: Vec<Point> = p[0].elements.iter().flat_map(|e| e.points()).collect();
        assert_eq!(points[0].y, points[1].y, "{points:?}");
    }

    #[test]
    fn grid_lock_snaps_points() {
        let mut ed = test_editor();
        run_str(&mut ed, "GRIDLOCK");
        run_str(&mut ed, "TOOL \"Line\"");
        press(&mut ed, (103, 97), Button::Select);
        press(&mut ed, (203, 97), Button::Adjust);
        let p = paths(&ed);
        for e in &p[0].elements {
            for q in e.points() {
                assert_eq!(snap(q, Some(ed.grid_snap())), q);
            }
        }
        assert!(matches!(p[0].elements[0], Element::Move(_)));
    }

    #[test]
    fn move_starts_a_new_part_of_the_path() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Polygon\"");
        for (x, y) in [(100, 100), (300, 100), (200, 300)] {
            press(&mut ed, (x, y), Button::Select);
        }
        run_str(&mut ed, "PATHMOVE");
        for (x, y) in [(180, 150), (220, 150)] {
            press(&mut ed, (x, y), Button::Select);
        }
        press(&mut ed, (200, 200), Button::Adjust);
        let kinds: Vec<&str> = paths(&ed)[0]
            .elements
            .iter()
            .map(|e| match e {
                Element::Move(_) => "M",
                Element::Line(_) => "L",
                Element::Curve(..) => "C",
                Element::Close => "Z",
            })
            .collect();
        assert_eq!(kinds, ["M", "L", "L", "Z", "M", "L", "L", "Z"]);
    }

    #[test]
    fn move_needs_a_segment_first() {
        let mut ed = test_editor();
        run_str(&mut ed, "PATHMOVE");
        assert!(ed.message.is_some(), "nothing being entered");
        run_str(&mut ed, "TOOL \"Line\"");
        press(&mut ed, (100, 100), Button::Select);
        ed.message = None;
        run_str(&mut ed, "PATHMOVE");
        assert!(ed.message.is_some(), "no segment yet");
    }

    #[test]
    fn toolbox_buttons_choose_tools() {
        let mut ed = test_editor();
        let r = ed.toolbox_rect();
        for (i, button) in BUTTONS.into_iter().enumerate() {
            let before = ed.tool;
            press(
                &mut ed,
                (r.x + 10, r.y + 10 + i as i32 * BUTTON),
                Button::Select,
            );
            let want = match button {
                ToolButton::Tool(tool) => tool,
                ToolButton::Move => before,
            };
            assert_eq!(ed.tool, want, "button {i}");
        }
    }
}
