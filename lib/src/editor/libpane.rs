// SPDX-License-Identifier: GPL-3.0-only
//! The library pane at the right of the window: every library object as
//! a picture with its name. Select on one picks it up to place, Menu on
//! one offers to rename or delete it, the wheel scrolls.

use std::cell::RefCell;

use tiny_skia::Pixmap;
use wimp::canvas::{Canvas, Rect};
use wimp::palette::{BLACK, DARK_BLUE, GREY1, GREY4, WHITE};

use super::{Action, Editor, MenuEvent};
use crate::drawfile::Drawing;
use crate::render;

/// Width of the pane, in logical pixels.
pub(super) const PANE_W: i32 = 132;
const THUMB_H: i32 = 64;
const PAD: i32 = 4;
/// The menu over a library object.
pub(super) const ITEM_MENU: &str = "Draw.LibraryObject";
const EMPTY: [&str; 4] = [
    "Select objects,",
    "then Menu >",
    "Library >",
    "Add selection",
];

/// A library object drawn small, for one name, time stored and scale.
pub(super) struct Thumb {
    name: String,
    time: u32,
    scale: i32,
    rgb: Vec<u32>,
}

/// Pictures already drawn.
#[derive(Default)]
pub(super) struct Thumbs(RefCell<Vec<Thumb>>);

impl Editor {
    /// Where the pane is; empty when it is hidden.
    pub(super) fn pane_rect(&self) -> Rect {
        let i = self.inner();
        let h = i.h - self.status_rect().h;
        if self.library_pane {
            Rect::new(i.right() - PANE_W, i.y, PANE_W, h)
        } else {
            Rect::new(i.right(), i.y, 0, h)
        }
    }

    fn header_h(&self) -> i32 {
        self.config.font.height + 2 * PAD
    }

    fn cell_h(&self) -> i32 {
        THUMB_H + self.config.font.height + 3 * PAD
    }

    /// The library objects that fit below the pane's title.
    fn pane_rows(&self) -> usize {
        let r = self.pane_rect();
        usize::try_from((r.h - self.header_h()) / self.cell_h()).unwrap_or(0)
    }

    /// The library object at window pixel `x, y` of the pane.
    fn pane_item_at(&self, x: i32, y: i32) -> Option<usize> {
        let r = self.pane_rect();
        let row = y - r.y - self.header_h();
        if !r.contains(x, y) || row < 0 {
            return None;
        }
        let i = self.pane_top + usize::try_from(row / self.cell_h()).ok()?;
        (i < self.config.library.borrow().names().len()).then_some(i)
    }

    /// Select picks the object up, or puts it down if it was carried.
    pub(super) fn pane_press(&mut self, x: i32, y: i32) -> Action {
        let Some(i) = self.pane_item_at(x, y) else {
            return Action::None;
        };
        let name = self.config.library.borrow().names()[i].to_owned();
        if self.carrying.as_ref().is_some_and(|c| c.name == name) {
            self.carrying = None;
            return Action::Redraw;
        }
        self.carry(&name)
    }

    /// Menu over a library object: its own menu; elsewhere `None`.
    pub(super) fn pane_menu(&mut self, x: i32, y: i32) -> Option<Action> {
        let i = self.pane_item_at(x, y)?;
        self.menu_target = Some(self.config.library.borrow().names()[i].to_owned());
        Some(
            self.with_menus(|popups, ctx| match popups.open(ITEM_MENU, x, y, ctx) {
                MenuEvent::None => MenuEvent::Redraw,
                event => event,
            }),
        )
    }

    /// Scrolls the pane by `rows`.
    pub(super) fn pane_scroll(&mut self, rows: i32) -> Action {
        let count = self.config.library.borrow().names().len();
        let last = count.saturating_sub(self.pane_rows());
        let top = self.pane_top as i64 + i64::from(rows);
        self.pane_top = usize::try_from(top.max(0)).unwrap_or(0).min(last);
        Action::Redraw
    }

    pub(super) fn draw_pane(&self, canvas: &mut Canvas) {
        let r = self.pane_rect();
        if r.w == 0 {
            return;
        }
        canvas.fill(r, GREY1);
        canvas.fill(Rect::new(r.x, r.y, 1, r.h), GREY4);
        let font = &self.config.font;
        let header = self.header_h();
        font.draw_str(canvas, r.x + PAD + 2, r.y + PAD, "Library", BLACK);
        canvas.fill(Rect::new(r.x, r.y + header - 1, r.w, 1), GREY4);
        let names: Vec<String> = {
            let library = self.config.library.borrow();
            library.names().into_iter().map(String::from).collect()
        };
        if names.is_empty() {
            for (n, line) in EMPTY.into_iter().enumerate() {
                let y = r.y + header + PAD + n as i32 * font.height;
                font.draw_str(canvas, r.x + PAD + 2, y, line, GREY4);
            }
            return;
        }
        let rows = names.iter().skip(self.pane_top).take(self.pane_rows());
        for (n, name) in rows.enumerate() {
            let y = r.y + header + n as i32 * self.cell_h();
            self.draw_item(canvas, Rect::new(r.x + 1, y, r.w - 1, self.cell_h()), name);
        }
    }

    fn draw_item(&self, canvas: &mut Canvas, cell: Rect, name: &str) {
        let font = &self.config.font;
        let carried = self.carrying.as_ref().is_some_and(|c| c.name == name);
        let thumb = Rect::new(cell.x + PAD, cell.y + PAD, cell.w - 2 * PAD, THUMB_H);
        canvas.fill(thumb, WHITE);
        self.draw_thumb(canvas, thumb, name);
        let frame = if carried { DARK_BLUE } else { GREY4 };
        canvas.frame(thumb, frame);
        if carried {
            canvas.frame(
                Rect::new(thumb.x + 1, thumb.y + 1, thumb.w - 2, thumb.h - 2),
                frame,
            );
        }
        let label_y = thumb.bottom() + PAD / 2;
        let label = Rect::new(thumb.x, label_y, thumb.w, font.height + 2);
        let ink = if carried {
            canvas.fill(label, DARK_BLUE);
            WHITE
        } else {
            BLACK
        };
        let chars = usize::try_from(thumb.w / font.width.max(1)).unwrap_or(0);
        let shown: String = name.chars().take(chars).collect();
        let x = thumb.x + (thumb.w - font.str_width(&shown)) / 2;
        font.draw_str(canvas, x, label_y + 1, &shown, ink);
    }

    /// The picture of `name` in `r`, drawn once per scale and kept.
    fn draw_thumb(&self, canvas: &mut Canvas, r: Rect, name: &str) {
        let s = canvas.scale();
        let Some(time) = self.config.library.borrow().get(name).map(|e| e.time) else {
            return;
        };
        let mut thumbs = self.thumbs.0.borrow_mut();
        let found = thumbs
            .iter()
            .position(|t| t.name == name && t.time == time && t.scale == s);
        let at = match found {
            Some(at) => at,
            None => {
                let Some(rgb) = self.render_thumb(name, (r.w - 2) * s, (r.h - 2) * s) else {
                    return;
                };
                thumbs.retain(|t| t.name != name);
                thumbs.push(Thumb {
                    name: name.into(),
                    time,
                    scale: s,
                    rgb,
                });
                thumbs.len() - 1
            }
        };
        canvas.blit_device((r.x + 1) * s, (r.y + 1) * s, (r.w - 2) * s, &thumbs[at].rgb);
    }

    /// `name` fitted into `w` by `h` device pixels on white.
    fn render_thumb(&self, name: &str, w: i32, h: i32) -> Option<Vec<u32>> {
        let mut drawing = Drawing::default();
        let object = self.config.library.borrow().instance(name, &mut drawing)?;
        let b = object.bbox()?;
        drawing.objects.push(object);
        let (w, h) = (u32::try_from(w).ok()?, u32::try_from(h).ok()?);
        let mut pixmap = Pixmap::new(w, h)?;
        pixmap.fill(tiny_skia::Color::WHITE);
        let margin = 3.0;
        let (bw, bh) = (
            f64::from((b.x1 - b.x0).max(1)),
            f64::from((b.y1 - b.y0).max(1)),
        );
        let k = ((f64::from(w) - 2.0 * margin) / bw).min((f64::from(h) - 2.0 * margin) / bh);
        let (ox, oy) = ((f64::from(w) - bw * k) / 2.0, (f64::from(h) - bh * k) / 2.0);
        let to_device = tiny_skia::Transform::from_row(
            k as f32,
            0.0,
            0.0,
            -k as f32,
            (ox - f64::from(b.x0) * k) as f32,
            (oy + f64::from(b.y1) * k) as f32,
        );
        let typeface = self.config.typeface();
        render::render(&drawing, &typeface, &mut pixmap.as_mut(), to_device, 0);
        let mut rgb = vec![0; (w * h) as usize];
        render::to_rgb(pixmap.data(), &mut rgb);
        Some(rgb)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, run_str, test_editor};
    use super::*;
    use crate::drawfile::{Object, Point};
    use crate::edit;
    use crate::style::Style;
    use wimp::input::Button;

    /// An editor whose library holds squares named `a`, `b` and `c`.
    fn with_three() -> Editor {
        let ed = test_editor();
        let square = Object::Path(
            Style::default().path(edit::rectangle(Point::new(0, 0), Point::new(4000, 2000))),
        );
        for name in ["a", "b", "c"] {
            ed.config
                .library
                .borrow_mut()
                .add(name, std::slice::from_ref(&square), None, 0)
                .expect("valid name");
        }
        ed
    }

    /// Window pixel in the middle of library object `i`'s picture.
    fn item(ed: &Editor, i: i32) -> (i32, i32) {
        let r = ed.pane_rect();
        (
            r.x + r.w / 2,
            r.y + ed.header_h() + i * ed.cell_h() + PAD + THUMB_H / 2,
        )
    }

    fn click_item(ed: &mut Editor, i: i32, button: Button) -> Action {
        let at = item(ed, i);
        press(ed, at, button)
    }

    fn press(ed: &mut Editor, (x, y): (i32, i32), button: Button) -> Action {
        ed.handle(Input::Motion { x, y });
        ed.handle(Input::Press { x, y, button })
    }

    #[test]
    fn select_picks_up_and_puts_back() {
        let mut ed = with_three();
        click_item(&mut ed, 1, Button::Select);
        assert_eq!(ed.carrying.as_ref().map(|c| c.name.as_str()), Some("b"));
        click_item(&mut ed, 1, Button::Select);
        assert!(ed.carrying.is_none());
        click_item(&mut ed, 2, Button::Select);
        press(&mut ed, (200, 200), Button::Select);
        assert_eq!(ed.doc.drawing.objects.len(), 1, "placed in the drawing");
    }

    #[test]
    fn menu_over_an_object_acts_on_it() {
        let mut ed = with_three();
        click_item(&mut ed, 0, Button::Menu);
        assert!(ed.popups.is_open());
        run_str(&mut ed, "LIBDELETE");
        assert_eq!(ed.config.library.borrow().names(), ["b", "c"]);
    }

    #[test]
    fn the_wheel_scrolls_the_pane() {
        let mut ed = with_three();
        ed.handle(Input::Resize { w: 640, h: 200 });
        assert_eq!(ed.pane_rows(), 1);
        let (x, y) = item(&ed, 0);
        ed.handle(Input::Motion { x, y });
        ed.handle(Input::Wheel(-5));
        assert_eq!(ed.pane_top, 2, "stops at the last");
        ed.handle(Input::Wheel(1));
        assert_eq!(ed.pane_top, 1);
    }

    #[test]
    fn pictures_show_the_objects() {
        let ed = with_three();
        let mut px = vec![0u32; 640 * 480];
        let mut canvas = Canvas::new(&mut px, 640, 480);
        ed.draw(&mut canvas);
        let (_, y) = item(&ed, 0);
        let row = &px[(y * 640) as usize..][..640];
        let r = ed.pane_rect();
        let thumb = &row[(r.x + PAD + 2) as usize..(r.right() - PAD - 2) as usize];
        assert!(thumb.contains(&0), "the square's black outline");
        assert!(thumb.contains(&WHITE));
        assert_eq!(ed.thumbs.0.borrow().len(), 3);
    }
}
