// SPDX-License-Identifier: GPL-3.0-only
//! The object library in a window: storing the selection under a name,
//! and carrying a library object with the pointer to place copies.

use std::rc::Rc;
use wimp::time::{SystemTime, UNIX_EPOCH};

use wimp::command::Call;
use wimp::input::Button;
use wimp::menus::{Entry, MenuDef, Submenu};

use super::prompt::Ask;
use super::tools::snap;
use super::{Action, Editor};
use crate::config::Config;
use crate::drawfile::{Drawing, Object, Point};
use crate::edit::{self, Linear};

/// A library object following the pointer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Carry {
    pub(super) name: String,
    pub(super) at: Point,
    /// Quarter turns anticlockwise, 0 to 3.
    pub(super) turns: u8,
}

impl Editor {
    /// Starts carrying library object `name`.
    pub(super) fn carry(&mut self, name: &str) -> Action {
        if self.config.library.borrow().get(name).is_none() {
            return self.say(format!("No {name} in the library"));
        }
        self.finish_pending();
        self.editing = None;
        let at = self.carry_at();
        self.carrying = Some(Carry {
            name: name.into(),
            at,
            turns: 0,
        });
        Action::Redraw
    }

    /// Turns the carried object, else the selection, by `quarters` of a
    /// turn anticlockwise (negative: clockwise), about its middle on the
    /// grid when that is locked, so what was on the grid stays on it.
    pub(super) fn turn(&mut self, quarters: i64) -> Action {
        if let Some(carry) = &mut self.carrying {
            carry.turns = (i64::from(carry.turns) + quarters).rem_euclid(4) as u8;
            return Action::Redraw;
        }
        let Some(b) = self.selection_box() else {
            return self.say("Nothing selected to turn");
        };
        let middle = snap(
            Point::new((b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2),
            self.snap_step(),
        );
        self.rotate_selection(middle, 90.0 * quarters as f64)
    }

    /// Where a newly picked object appears: the middle of the view.
    fn carry_at(&self) -> Point {
        let r = self.drawing_rect();
        snap(self.to_draw(r.x + r.w / 2, r.y + r.h / 2), self.snap_step())
    }

    /// Places a copy of the carried object: Select places it and stops
    /// carrying, Adjust places it and carries on.
    pub(super) fn place(&mut self, button: Button) -> Action {
        let Some(carry) = self.carrying.clone() else {
            return Action::None;
        };
        if button == Button::Select {
            self.carrying = None;
        }
        let layer = self.layers.current;
        let (config, step) = (Rc::clone(&self.config), self.snap_step());
        let mut placed = None;
        self.doc.edit(|d| {
            if let Some(mut object) = instance(&config, &carry, d, step) {
                object.set_layer(layer);
                d.objects.push(object);
                placed = Some(d.objects.len() - 1);
            }
        });
        self.selection = placed.into_iter().collect();
        Action::Redraw
    }

    /// The carried object as placed now, added to `d` for showing.
    /// Only while the pointer is over the drawing area.
    pub(super) fn show_carried(&self, d: &mut Drawing) {
        let Some(carry) = &self.carrying else {
            return;
        };
        if !self
            .pointer
            .is_some_and(|(x, y)| self.drawing_rect().contains(x, y))
        {
            return;
        }
        if let Some(object) = instance(&self.config, carry, d, self.snap_step()) {
            d.objects.push(object);
        }
    }

    /// Asks for the name to store the selection under.
    pub(super) fn library_add(&mut self) -> Action {
        if self.selection.is_empty() {
            return self.say("Select what to add to the library");
        }
        self.ask(Ask::LibraryAdd, "")
    }

    /// Stores the selection, in drawing order, as `name`.
    pub(super) fn library_store(&mut self, name: &str) -> Action {
        let mut selected = self.selection.clone();
        selected.sort_unstable();
        let objects: Vec<Object> = selected
            .iter()
            .map(|&i| self.doc.drawing.objects[i].clone())
            .collect();
        let added =
            self.config
                .library
                .borrow_mut()
                .add(name, &objects, self.doc.drawing.fonts(), now());
        match added {
            Ok(replaced) => {
                let verb = if replaced { "Replaced" } else { "Added" };
                self.library_saved(format!("{verb} {name} in the library"))
            }
            Err(e) => self.say(e),
        }
    }

    pub(super) fn library_rename(&mut self, from: &str, to: &str) -> Action {
        let renamed = self.config.library.borrow_mut().rename(from, to);
        match renamed {
            Ok(()) => self.library_saved(format!("Renamed {from} to {to}")),
            Err(e) => self.say(e),
        }
    }

    pub(super) fn library_delete(&mut self, name: &str) -> Action {
        if !self.config.library.borrow_mut().remove(name) {
            return self.say(format!("No {name} in the library"));
        }
        if self.carrying.as_ref().is_some_and(|c| c.name == name) {
            self.carrying = None;
        }
        self.library_saved(format!("Deleted {name} from the library"))
    }

    /// Writes the changed library to its file, says `done`, and has
    /// every window show the change.
    pub(super) fn library_saved(&mut self, done: String) -> Action {
        let saved = self.config.library.borrow().save();
        match saved {
            Ok(()) => self.say(done),
            Err(e) => self.say(format!("{done}, but the library was not saved: {e}")),
        };
        Action::RedrawAll
    }

    /// The library object a command names, else the one the menu was
    /// opened over.
    pub(super) fn library_name(&self, call: &wimp::command::Call) -> Option<String> {
        call.str()
            .map(String::from)
            .or_else(|| self.menu_target.clone())
    }

    /// The Library menu: the objects, then what can be done.
    pub(super) fn library_menu(&self) -> MenuDef {
        let library = self.config.library.borrow();
        let mut entries: Vec<Entry> = library
            .names()
            .into_iter()
            .enumerate()
            .map(|(i, name)| Entry {
                label: name.into(),
                command: Some(vec![Call::new("LIBPLACE").with(name)]),
                submenu: Some(Submenu::Dynamic(format!("LIB{i}"))),
                separator_after: false,
            })
            .collect();
        if let Some(last) = entries.last_mut() {
            last.separator_after = true;
        }
        let actions = [
            ("Show library", "LIBPANE"),
            ("Add selection...", "LIBADD"),
            ("Load library...", "LIBLOAD"),
            ("Save library as...", "LIBSAVE"),
        ];
        entries.extend(actions.map(|(label, command)| entry(label, Call::new(command))));
        MenuDef {
            title: "Library".into(),
            entries,
        }
    }

    /// The menu of library object `i`.
    pub(super) fn library_object_menu(&self, i: usize) -> Option<MenuDef> {
        let library = self.config.library.borrow();
        let name = *library.names().get(i)?;
        Some(MenuDef {
            title: name.into(),
            entries: vec![
                entry("Place", Call::new("LIBPLACE").with(name)),
                entry("Rename...", Call::new("LIBRENAME").with(name)),
                entry("Delete", Call::new("LIBDELETE").with(name)),
            ],
        })
    }
}

/// The carried object as placed now, its fonts added to `d`: turned
/// about its middle, which goes to the pointer. With the grid locked
/// (`step`) the middle is a grid point, so the turn and the move keep
/// what was on the grid on it.
fn instance(config: &Config, carry: &Carry, d: &mut Drawing, step: Option<f64>) -> Option<Object> {
    let mut object = config.library.borrow().instance(&carry.name, d)?;
    let b = object.bbox()?;
    let middle = snap(Point::new((b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2), step);
    if carry.turns != 0 {
        edit::linear(
            &mut object,
            &Linear::rotation(middle, 90.0 * f64::from(carry.turns)),
        );
        edit::rebox(&mut object, &config.typeface(), d.fonts());
    }
    edit::translate(&mut object, carry.at.x - middle.x, carry.at.y - middle.y);
    Some(object)
}

fn entry(label: &str, call: Call) -> Entry {
    Entry {
        label: label.into(),
        command: Some(vec![call]),
        submenu: None,
        separator_after: false,
    }
}

/// Seconds since 1970, as library objects keep the time.
fn now() -> u32 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u32::try_from(d.as_secs()).unwrap_or(u32::MAX))
}

#[cfg(test)]
mod tests {
    use super::super::{Input, run_str, test_editor};
    use super::*;
    use crate::drawfile::Bbox;
    use crate::style::Style;
    use wimp::keymap::{Key, Stroke};

    fn square(ed: &mut Editor, x: i32, y: i32, size: i32) {
        let elements = edit::rectangle(Point::new(x, y), Point::new(x + size, y + size));
        let object = Object::Path(Style::default().path(elements));
        ed.doc.edit(|d| d.objects.push(object));
    }

    fn typed(ed: &mut Editor, s: &str) {
        s.chars().for_each(|c| {
            ed.handle(Input::Char(c));
        });
        ed.handle(Input::Key(Stroke::plain(Key::Return)));
    }

    /// Clicks at window pixel `x, y`; the draw point there.
    fn click(ed: &mut Editor, (x, y): (i32, i32), button: Button) -> Point {
        ed.handle(Input::Motion { x, y });
        ed.handle(Input::Press { x, y, button });
        ed.to_draw(x, y)
    }

    fn boxes(ed: &Editor) -> Vec<Bbox> {
        ed.doc
            .drawing
            .objects
            .iter()
            .filter_map(Object::bbox)
            .collect()
    }

    /// An editor whose library holds `part`, a 2000 unit square stored
    /// from (300, 300), off the grid.
    fn with_part() -> Editor {
        let mut ed = test_editor();
        square(&mut ed, 300, 300, 2000);
        ed.selection = vec![0];
        run_str(&mut ed, "LIBADD");
        typed(&mut ed, "part");
        ed.doc.edit(|d| d.objects.clear());
        ed.selection.clear();
        ed
    }

    #[test]
    fn the_selection_goes_into_the_library_under_a_name() {
        let ed = with_part();
        assert_eq!(ed.config.library.borrow().names(), ["part"]);
        assert_eq!(ed.message.as_deref(), Some("Added part in the library"));
        assert!(ed.library_menu().entries.iter().any(|e| e.label == "part"));
    }

    #[test]
    fn select_places_one_adjust_places_more() {
        let mut ed = with_part();
        run_str(&mut ed, "LIBPLACE \"part\"");
        let at = [
            click(&mut ed, (200, 200), Button::Adjust),
            click(&mut ed, (400, 200), Button::Select),
        ];
        assert_eq!(ed.selection, [1], "the last one placed");
        click(&mut ed, (300, 300), Button::Select);
        let middles: Vec<Point> = boxes(&ed)
            .iter()
            .map(|b| Point::new((b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2))
            .collect();
        assert_eq!(middles, at, "Select stopped carrying");
    }

    #[test]
    fn with_the_grid_locked_placing_moves_by_whole_steps() {
        let mut ed = with_part();
        run_str(&mut ed, "GRIDLOCK");
        let step = ed.grid_snap();
        run_str(&mut ed, "LIBPLACE \"part\"");
        click(&mut ed, (313, 177), Button::Select);
        let b = boxes(&ed)[0];
        let steps = |v: i32| f64::from(v - 300) / step;
        let whole = |v: f64| (v - v.round()).abs() < 1e-3;
        assert!(whole(steps(b.x0)) && whole(steps(b.y0)), "{b:?}");
    }

    /// An editor on a 0.1 in grid in halves, whose library holds `wide`,
    /// a rectangle three steps by one with its corners on the grid.
    fn with_wide() -> (Editor, i32) {
        let mut ed = test_editor();
        run_str(&mut ed, "GRIDSPACING \"0.1in\"");
        let step = 2304;
        let elements = edit::rectangle(Point::new(step, step), Point::new(4 * step, 2 * step));
        let mut path = Style::default().path(elements);
        path.bbox = edit::path_bbox(&path);
        ed.doc.edit(|d| d.objects.push(Object::Path(path)));
        ed.selection = vec![0];
        run_str(&mut ed, "LIBADD");
        typed(&mut ed, "wide");
        ed.doc.edit(|d| d.objects.clear());
        ed.selection.clear();
        (ed, step)
    }

    #[test]
    fn r_turns_what_is_being_placed() {
        let cases = [
            ("", true),
            ("r", false),
            ("R", false),
            ("rR", true),
            ("rr", true),
        ];
        for (keys, wide) in cases {
            let (mut ed, _) = with_wide();
            run_str(&mut ed, "LIBPLACE \"wide\"");
            keys.chars().for_each(|c| {
                ed.handle(Input::Char(c));
            });
            click(&mut ed, (200, 200), Button::Select);
            let b = boxes(&ed)[0];
            assert_eq!(b.x1 - b.x0 > b.y1 - b.y0, wide, "{keys:?}: {b:?}");
        }
    }

    #[test]
    fn turning_on_the_grid_stays_on_the_grid() {
        let (mut ed, step) = with_wide();
        run_str(&mut ed, "GRIDLOCK");
        run_str(&mut ed, "LIBPLACE \"wide\"");
        ed.handle(Input::Char('r'));
        click(&mut ed, (313, 177), Button::Select);
        run_str(&mut ed, "TURN -1");
        let Object::Path(p) = &ed.doc.drawing.objects[0] else {
            panic!("the rectangle");
        };
        for q in p.elements.iter().flat_map(|e| e.points()) {
            assert_eq!((q.x % step, q.y % step), (0, 0), "{q:?}");
        }
    }

    #[test]
    fn escape_stops_and_new_objects_go_on_the_current_layer() {
        let mut ed = with_part();
        ed.layers.current = 3;
        run_str(&mut ed, "LIBPLACE \"part\"");
        ed.handle(Input::Key(Stroke::plain(Key::Escape)));
        assert!(ed.carrying.is_none());
        run_str(&mut ed, "LIBPLACE \"part\"");
        click(&mut ed, (200, 200), Button::Select);
        assert_eq!(ed.doc.drawing.objects[0].layer(), 3);
    }

    #[test]
    fn rename_and_delete() {
        let mut ed = with_part();
        run_str(&mut ed, "LIBRENAME \"part\"");
        ed.handle(Input::Key(Stroke::plain(Key::Backspace)));
        typed(&mut ed, "s");
        assert_eq!(ed.config.library.borrow().names(), ["pars"]);
        run_str(&mut ed, "LIBDELETE \"pars\"");
        assert!(ed.config.library.borrow().names().is_empty());
        run_str(&mut ed, "LIBPLACE \"pars\"");
        assert!(ed.carrying.is_none());
    }
}
