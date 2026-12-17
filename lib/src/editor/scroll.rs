// SPDX-License-Identifier: GPL-3.0-only
//! Scrolling: arrows, wells, slider drags and the wheel. The scrollable
//! area is the paper plus wherever objects lie outside it; extents are
//! measured in logical pixels at the current zoom.

use wimp::furniture::{self, Extent, Part};

use super::tools::Drag;
use super::{Action, Editor};
use crate::drawfile::Bbox;
use crate::edit;

/// Pixels per scroll arrow click.
pub(super) const ARROW_PX: i32 = 32;
/// Pixels per wheel notch.
pub(super) const WHEEL_PX: i32 = 48;

impl Editor {
    /// Paper and objects together, in draw units.
    fn scroll_area(&self) -> Bbox {
        let paper = self.paper();
        edit::union(&self.doc.drawing.objects).map_or(paper, |b| b.union(paper))
    }

    /// Vertical and horizontal extents for the scroll bars.
    pub(super) fn extents(&self) -> (Extent, Extent) {
        let (a, k, r) = (self.scroll_area(), self.view.k(), self.drawing_rect());
        let px = |v: i32| (f64::from(v) * k).round() as i32;
        let vertical = Extent {
            total: px(a.y1 - a.y0),
            visible: r.h,
            offset: px(a.y1 - self.view.top),
        };
        let horizontal = Extent {
            total: px(a.x1 - a.x0),
            visible: r.w,
            offset: px(self.view.left - a.x0),
        };
        (vertical, horizontal)
    }

    /// Scrolls by `dx, dy` logical pixels, within the scroll area.
    pub(super) fn scroll_px(&mut self, dx: i32, dy: i32) -> Action {
        let k = self.view.k();
        let before = self.view;
        self.view.left += (f64::from(dx) / k).round() as i32;
        self.view.top -= (f64::from(dy) / k).round() as i32;
        self.clamp_view();
        if self.view == before {
            Action::None
        } else {
            Action::Redraw
        }
    }

    /// Keeps the view inside the scroll area where it fits.
    pub(super) fn clamp_view(&mut self) {
        let (a, k, r) = (self.scroll_area(), self.view.k(), self.drawing_rect());
        let (w, h) = (
            (f64::from(r.w) / k).round() as i32,
            (f64::from(r.h) / k).round() as i32,
        );
        self.view.left = self.view.left.min(a.x1 - w).max(a.x0);
        self.view.top = self.view.top.max(a.y0 + h).min(a.y1);
    }

    /// A press in a scroll well: on the slider it starts a drag, beside
    /// it it pages towards the press (Adjust: away from it).
    pub(super) fn well_press(&mut self, vertical: bool, x: i32, y: i32, reverse: i32) -> Action {
        let (well, extent) = self.well(vertical);
        let s = furniture::slider(well, extent, vertical);
        if s.contains(x, y) {
            let grab = if vertical { y - s.y } else { x - s.x };
            self.drag = Some(Drag::Slider { vertical, grab });
            return Action::None;
        }
        let before = if vertical { y < s.y } else { x < s.x };
        let dir = if before { -1 } else { 1 } * reverse;
        let r = self.drawing_rect();
        if vertical {
            self.scroll_px(0, dir * r.h)
        } else {
            self.scroll_px(dir * r.w, 0)
        }
    }

    pub(super) fn drag_slider(&mut self, vertical: bool, grab: i32, x: i32, y: i32) -> Action {
        let (well, extent) = self.well(vertical);
        let edge = if vertical { y } else { x } - grab;
        let offset = furniture::offset_at(well, extent, vertical, edge);
        let (dx, dy) = if vertical {
            (0, offset - extent.offset)
        } else {
            (offset - extent.offset, 0)
        };
        self.scroll_px(dx, dy)
    }

    fn well(&self, vertical: bool) -> (wimp::canvas::Rect, Extent) {
        let (v, h) = self.extents();
        if vertical {
            (self.layout.rect(Part::VWell), v)
        } else {
            (self.layout.rect(Part::HWell), h)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, test_editor};
    use super::*;
    use wimp::input::Button;

    #[test]
    fn scrolling_stays_on_the_paper() {
        let mut ed = test_editor();
        let start = ed.view;
        assert_eq!(ed.scroll_px(0, -100), Action::None, "already at the top");
        assert_eq!(ed.scroll_px(-100, 0), Action::None, "already at the left");
        assert_eq!(ed.scroll_px(0, 100), Action::Redraw);
        assert_eq!(ed.view.top, start.top - 100 * 512);
        ed.scroll_px(0, 100_000);
        let (v, _) = ed.extents();
        assert_eq!(v.offset, v.total - v.visible, "at the bottom");
    }

    #[test]
    fn dragging_the_vertical_slider_scrolls() {
        let mut ed = test_editor();
        let (well, extent) = ed.well(true);
        let s = furniture::slider(well, extent, true);
        let (x, y) = (s.x + s.w / 2, s.y + 2);
        ed.handle(Input::Press {
            x,
            y,
            button: Button::Select,
        });
        ed.handle(Input::Motion { x, y: y + 100 });
        assert!(ed.extents().0.offset > 100, "{:?}", ed.extents().0);
        ed.handle(Input::Release {
            button: Button::Select,
        });
        let after = ed.view;
        ed.handle(Input::Motion { x, y: y + 200 });
        assert_eq!(ed.view, after, "released");
    }
}
