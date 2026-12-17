// SPDX-License-Identifier: GPL-3.0-only
//! Commands, named as in keys and menus files. Each has help text for
//! menus and `--help`, and a handler.

use std::rc::Rc;

use wimp::command::{Arg, Call};
use wimp::popups::MenuHost;

use super::files::Purpose;
use super::prompt::Ask;
use super::tools::Tool;
use super::{Action, Editor};
use crate::drawfile::{Bbox, Cap, Colour, Join, Object, Point};
use crate::edit::{self, Linear, Scale};
use crate::layers;
use crate::points::{self, PointRef};
use crate::style::{self, Change, POINT};
use crate::units::Unit;
use crate::view::mm;
use wimp::menus::{Entry, MenuDef, Submenu};

type Handler = fn(&mut Editor, &Call) -> Action;

/// A command: name, help text, handler.
pub struct Command {
    pub name: &'static str,
    pub help: &'static str,
    run: Handler,
}

const fn cmd(name: &'static str, help: &'static str, run: Handler) -> Command {
    Command { name, help, run }
}

/// Every command drawplus knows.
pub static COMMANDS: &[Command] = &[
    cmd(
        "INFO",
        "Which drawplus this is: version, authors, license",
        |ed, _| {
            ed.popups.close();
            ed.info.open(&ed.config.about);
            Action::Redraw
        },
    ),
    cmd("SAVE", "Save under a name you can change", |ed, _| {
        ed.pick_save()
    }),
    cmd("QUICKSAVE", "Save under the current name", |ed, _| {
        if ed.doc.path.is_some() {
            ed.save()
        } else {
            ed.pick_save()
        }
    }),
    cmd(
        "EXPORTSVG",
        "Export the shown layers as an SVG file",
        |ed, _| ed.pick_export(Purpose::ExportSvg),
    ),
    cmd(
        "EXPORTPDF",
        "Export the shown layers on the paper as a PDF file, true size",
        |ed, _| ed.pick_export(Purpose::ExportPdf),
    ),
    cmd(
        "PRINT",
        "Print the shown layers on the paper, true size, with the print command",
        |ed, _| ed.print(),
    ),
    cmd("OPEN", "Open a Draw file in a new window", |ed, _| {
        ed.pick_open()
    }),
    cmd("NEWFILE", "Open a window on a new drawing", |ed, _| {
        wimp::app::View::new_window(ed).map_or(Action::None, |e| Action::Open(Box::new(e)))
    }),
    cmd(
        "CLOSEWINDOW",
        "Close this window, asking if changes would be lost",
        |ed, _| ed.request_close(),
    ),
    cmd("UNDO", "Undo the last change", |ed, _| {
        let done = ed.doc.undo();
        ed.after_history(done, "Nothing to undo")
    }),
    cmd("REDO", "Redo the last undone change", |ed, _| {
        let done = ed.doc.redo();
        ed.after_history(done, "Nothing to redo")
    }),
    cmd("SELECTALL", "Select every object", |ed, _| {
        ed.selection = (0..ed.doc.drawing.objects.len())
            .filter(|&i| ed.pickable(&ed.doc.drawing.objects[i]))
            .collect();
        Action::Redraw
    }),
    cmd("CLEARSEL", "Clear the selection", |ed, _| {
        ed.selection.clear();
        Action::Redraw
    }),
    cmd("COPY", "Copy the selection, a little offset", copy),
    cmd(
        "DELETE",
        "Delete the selection, or the chosen point of a path",
        delete,
    ),
    cmd(
        "EDITPATH",
        "Edit the points of the selected path",
        |ed, _| match (ed.editing, ed.selection.as_slice()) {
            (Some(_), _) => {
                ed.editing = None;
                Action::Redraw
            }
            (None, &[i]) => ed.edit_path(i),
            (None, _) => ed.say("Select one path to edit its points"),
        },
    ),
    cmd(
        "ADDPOINT",
        "Add a point halfway along the segment before the chosen one",
        |ed, _| {
            let element = ed.chosen_element();
            ed.change_path(|p| {
                let e = element.filter(|&e| e > 0 && points::start_of(p, e).is_some())?;
                points::split(p, e, 0.5)
                    .then(|| PointRef::anchor(p, e))
                    .flatten()
            })
        },
    ),
    cmd(
        "TOLINE",
        "Make the segment before the chosen point straight",
        |ed, _| {
            let element = ed.chosen_element();
            ed.change_path(|p| {
                let e = element?;
                points::to_line(p, e)
                    .then(|| PointRef::anchor(p, e))
                    .flatten()
            })
        },
    ),
    cmd(
        "TOCURVE",
        "Make the segment before the chosen point a curve",
        |ed, _| {
            let element = ed.chosen_element();
            ed.change_path(|p| {
                let e = element?;
                points::to_curve(p, e)
                    .then(|| PointRef::anchor(p, e))
                    .flatten()
            })
        },
    ),
    cmd("GROUP", "Group the selected objects", group),
    cmd("UNGROUP", "Split the selected groups", ungroup),
    cmd("TOFRONT", "Bring the selection to the front", |ed, _| {
        restack(ed, true)
    }),
    cmd("TOBACK", "Send the selection to the back", |ed, _| {
        restack(ed, false)
    }),
    cmd(
        "ESCAPE",
        "Abandon what is being entered, or clear the selection",
        |ed, _| {
            if ed.carrying.take().is_none()
                && ed.pending.take().is_none()
                && ed.editing.take().is_none()
            {
                ed.selection.clear();
            }
            Action::Redraw
        },
    ),
    cmd(
        "LIBPLACE",
        "Pick up a library object to place copies of it",
        |ed, call| match ed.library_name(call) {
            Some(name) => ed.carry(&name),
            None => ed.say("LIBPLACE needs a library object's name"),
        },
    ),
    cmd(
        "TURN",
        "Turn what is being placed, else the selection, by a quarter (TURN -1: clockwise)",
        |ed, call| ed.turn(call.int().unwrap_or(1)),
    ),
    cmd(
        "LIBADD",
        "Add the selection to the library under a name",
        |ed, _| ed.library_add(),
    ),
    cmd(
        "LIBRENAME",
        "Rename a library object",
        |ed, call| match ed.library_name(call) {
            Some(name) => ed.ask(Ask::LibraryRename(name.clone()), &name),
            None => ed.say("LIBRENAME needs a library object's name"),
        },
    ),
    cmd(
        "LIBDELETE",
        "Delete a library object",
        |ed, call| match ed.library_name(call) {
            Some(name) => ed.library_delete(&name),
            None => ed.say("LIBDELETE needs a library object's name"),
        },
    ),
    cmd("LIBLOAD", "Use the library in another file", |ed, _| {
        ed.pick_library_load()
    }),
    cmd(
        "LIBSAVE",
        "Save the library to another file and keep it there",
        |ed, _| ed.pick_library_save(),
    ),
    cmd(
        "PATHMOVE",
        "Start a new part of the path being entered (Draw's Move)",
        |ed, _| ed.path_move(),
    ),
    cmd(
        "TOOL",
        "Choose a tool: Select, Line, Polygon, Curve, ClosedCurve, Rectangle, Ellipse, Text",
        |ed, call| match call.str().and_then(Tool::by_name) {
            Some(tool) => ed.set_tool(tool),
            None => ed.say(format!("No tool {:?}", call.str().unwrap_or_default())),
        },
    ),
    cmd(
        "WIDTH",
        "Line width in draw units (640 per point), 0 is thin",
        |ed, call| style_cmd(ed, call, |a| int(a).map(|w| Change::Width(w.max(0) as u32))),
    ),
    cmd(
        "LINECOLOUR",
        "Line colour: &RRGGBB or \"none\"",
        |ed, call| style_cmd(ed, call, |a| colour(a).map(Change::Line)),
    ),
    cmd(
        "FILLCOLOUR",
        "Fill colour: &RRGGBB or \"none\"",
        |ed, call| style_cmd(ed, call, |a| colour(a).map(Change::Fill)),
    ),
    cmd("TEXTCOLOUR", "Text colour: &RRGGBB", |ed, call| {
        style_cmd(ed, call, |a| colour(a).map(Change::TextColour))
    }),
    cmd(
        "PATTERN",
        "Line pattern: 0 solid, 1 dashed, 2 dotted, 3 dash dot",
        |ed, call| {
            style_cmd(ed, call, |a| {
                int(a)
                    .filter(|&n| (0..style::PATTERNS.len() as i64).contains(&n))
                    .map(|n| Change::Pattern(n as usize))
            })
        },
    ),
    cmd(
        "JOIN",
        "Line join: Mitred, Round or Bevelled",
        |ed, call| style_cmd(ed, call, |a| join(a).map(Change::Join)),
    ),
    cmd(
        "STARTCAP",
        "Line start: Butt, Round, Square or Triangle",
        |ed, call| style_cmd(ed, call, |a| cap(a).map(Change::StartCap)),
    ),
    cmd(
        "ENDCAP",
        "Line end: Butt, Round, Square or Triangle",
        |ed, call| style_cmd(ed, call, |a| cap(a).map(Change::EndCap)),
    ),
    cmd("WINDING", "Fill rule: NonZero or EvenOdd", |ed, call| {
        style_cmd(ed, call, |a| match a {
            Some(Arg::Str(s)) if s == "NonZero" => Some(Change::EvenOdd(false)),
            Some(Arg::Str(s)) if s == "EvenOdd" => Some(Change::EvenOdd(true)),
            _ => None,
        })
    }),
    cmd(
        "FONT",
        "Font by RISC OS name, e.g. \"Trinity.Bold\"",
        |ed, call| {
            style_cmd(ed, call, |a| match a {
                Some(Arg::Str(s)) if !s.is_empty() => Some(Change::Font(s.clone())),
                _ => None,
            })
        },
    ),
    cmd("FONTSIZE", "Font size in points", |ed, call| {
        style_cmd(ed, call, |a| {
            int(a)
                .filter(|&n| n > 0)
                .map(|n| Change::FontSize(n as u32 * POINT))
        })
    }),
    cmd(
        "FLIP",
        "Mirror the selection: Horizontal or Vertical",
        |ed, call| {
            let horizontal = match call.str() {
                Some("Horizontal") => true,
                Some("Vertical") => false,
                _ => return ed.say("FLIP needs \"Horizontal\" or \"Vertical\""),
            };
            let Some(b) = ed.selection_box() else {
                return ed.say("Nothing selected");
            };
            ed.transform_selection(&Linear::mirror(centre(b), horizontal))
        },
    ),
    cmd(
        "ROTATE",
        "Rotate the selection anticlockwise by degrees; asks without one",
        |ed, call| match (call.int(), ed.selection_box()) {
            (_, None) => ed.say("Nothing selected"),
            (Some(degrees), Some(b)) => ed.rotate_selection(centre(b), degrees as f64),
            (None, Some(_)) => ed.ask(Ask::Rotate, ""),
        },
    ),
    cmd(
        "MAGNIFY",
        "Scale the selection by a percentage",
        |ed, call| match call.int().filter(|&p| p > 0) {
            Some(p) => {
                let f = p as f64 / 100.0;
                magnify_selection(ed, f)
            }
            None => ed.say("MAGNIFY needs a percentage"),
        },
    ),
    cmd("ZOOM", "Zoom ratio, e.g. \"2:1\"", |ed, call| {
        match call.str().and_then(ratio) {
            Some(zoom) => {
                let r = ed.drawing_rect();
                let (x, y) = (f64::from(r.w) / 2.0, f64::from(r.h) / 2.0);
                ed.view = ed.view.zoomed(zoom, x, y);
                ed.clamp_view();
                Action::Redraw
            }
            None => ed.say("ZOOM needs a ratio like \"2:1\""),
        }
    }),
    cmd("GRIDSHOW", "Toggle showing the grid", |ed, _| {
        ed.options.grid_shown = !ed.options.grid_shown;
        Action::Redraw
    }),
    cmd("GRIDLOCK", "Toggle snapping points to the grid", |ed, _| {
        ed.options.grid_locked = !ed.options.grid_locked;
        Action::Redraw
    }),
    cmd(
        "GRIDSPACING",
        "Grid spacing, e.g. \"2.54mm\" or \"0.1in\"; asks without one",
        |ed, call| match call.str() {
            Some(text) => ed.set_grid_spacing(text),
            None => ed.ask_grid_spacing(),
        },
    ),
    cmd(
        "GRIDDIV",
        "Divisions of the grid points snap to; asks without a number",
        |ed, call| match call.int() {
            Some(n) => ed.set_grid_divisions(n),
            None => {
                let current = ed.options.grid_divisions.to_string();
                ed.ask(Ask::GridDivisions, &current)
            }
        },
    ),
    cmd("RULERS", "Toggle this drawing's rulers", |ed, _| {
        ed.rulers = !ed.rulers;
        ed.doc_settings.rulers = Some(ed.rulers);
        ed.clamp_view();
        Action::Redraw
    }),
    cmd("LIBPANE", "Toggle this drawing's library pane", |ed, _| {
        ed.library_pane = !ed.library_pane;
        ed.doc_settings.library = Some(ed.library_pane);
        ed.clamp_view();
        Action::Redraw
    }),
    cmd(
        "UNITS",
        "This drawing's units: \"mm\", \"cm\", \"in\" or \"pt\"; saved with it",
        |ed, call| ed.set_units(call.str().unwrap_or_default()),
    ),
    cmd(
        "MAKEDEFAULT",
        "Make this drawing's units, rulers, library pane, paper and grid the defaults",
        |ed, _| ed.make_default(),
    ),
    cmd(
        "PAPER",
        "Paper size, \"A0\" to \"A5\"",
        |ed, call| match call.str().and_then(paper_size) {
            Some(size) => {
                ed.options.paper = size;
                ed.clamp_view();
                Action::Redraw
            }
            None => ed.say("PAPER needs \"A0\" to \"A5\""),
        },
    ),
    cmd("LANDSCAPE", "Toggle landscape paper", |ed, _| {
        ed.options.landscape = !ed.options.landscape;
        ed.clamp_view();
        Action::Redraw
    }),
    cmd(
        "LAYER",
        "Put new objects on this layer",
        |ed, call| match ed.layer_arg(call) {
            Ok(n) => {
                ed.layers.current = n;
                Action::Redraw
            }
            Err(action) => action,
        },
    ),
    cmd("LAYERSHOW", "Show or hide a layer", |ed, call| {
        match ed.layer_arg(call) {
            Ok(n) => {
                let hidden = !ed.layers.get(n).hidden;
                ed.layers.get_mut(n).hidden = hidden;
                ed.drop_unpickable();
                Action::Redraw
            }
            Err(action) => action,
        }
    }),
    cmd(
        "LAYERLOCK",
        "Lock or unlock a layer against selecting",
        |ed, call| match ed.layer_arg(call) {
            Ok(n) => {
                let locked = !ed.layers.get(n).locked;
                ed.layers.get_mut(n).locked = locked;
                ed.drop_unpickable();
                Action::Redraw
            }
            Err(action) => action,
        },
    ),
    cmd("LAYERNAME", "Rename a layer", |ed, call| {
        match ed.layer_arg(call) {
            Ok(n) => {
                let name = ed.layers.get(n).name.clone().unwrap_or_default();
                ed.ask(Ask::LayerName(n), &name)
            }
            Err(action) => action,
        }
    }),
    cmd("TOLAYER", "Move the selection to a layer", |ed, call| {
        let n = match ed.layer_arg(call) {
            Ok(n) => n,
            Err(action) => return action,
        };
        if ed.selection.is_empty() {
            return ed.say("Nothing selected");
        }
        let selected = ed.selection.clone();
        ed.doc
            .edit(|d| selected.iter().for_each(|&i| d.objects[i].set_layer(n)));
        ed.drop_unpickable();
        Action::Redraw
    }),
    cmd(
        "LAYERNEW",
        "Start a new layer and draw on it",
        |ed, _| match ed.layers.free(&ed.doc.drawing) {
            Some(n) => {
                ed.layers.get_mut(n).name = Some(format!("Layer {n}"));
                ed.layers.current = n;
                ed.say(format!("New objects go on layer {n}"))
            }
            None => ed.say("All 32 layers are in use"),
        },
    ),
    cmd("LAYERSHOWALL", "Show every layer", |ed, _| {
        for n in 0..layers::COUNT {
            ed.layers.get_mut(n).hidden = false;
        }
        Action::Redraw
    }),
    cmd(
        "SCROLL",
        "Scroll: Up, Down, Left, Right, PageUp or PageDown",
        |ed, call| {
            let page = ed.drawing_rect().h;
            let step = super::scroll::ARROW_PX;
            let (dx, dy) = match call.str() {
                Some("Up") => (0, -step),
                Some("Down") => (0, step),
                Some("Left") => (-step, 0),
                Some("Right") => (step, 0),
                Some("PageUp") => (0, -page),
                Some("PageDown") => (0, page),
                _ => (0, 0),
            };
            ed.scroll_px(dx, dy)
        },
    ),
];

/// The command named `name`.
pub fn find(name: &str) -> Option<&'static Command> {
    COMMANDS.iter().find(|c| c.name == name)
}

impl Editor {
    /// Runs a command sequence.
    pub fn run(&mut self, calls: &[Call]) -> Action {
        calls.iter().fold(Action::None, |action, call| {
            let next = match find(&call.name) {
                Some(c) => (c.run)(self, call),
                None => self.say(format!("Unknown command {}", call.name)),
            };
            action.and(next)
        })
    }

    /// Drops objects from the selection that can no longer be picked.
    fn drop_unpickable(&mut self) {
        let objects = &self.doc.drawing.objects;
        let keep: Vec<usize> = self
            .selection
            .iter()
            .copied()
            .filter(|&i| objects.get(i).is_some_and(|o| self.pickable(o)))
            .collect();
        self.selection = keep;
        self.editing = self.editing.filter(|e| self.selection.contains(&e.object));
    }

    fn after_history(&mut self, done: bool, nothing: &str) -> Action {
        let count = self.doc.drawing.objects.len();
        self.selection.retain(|&i| i < count);
        self.pending = None;
        self.editing = None;
        if done {
            Action::Redraw
        } else {
            self.say(nothing)
        }
    }

    /// The style change a style command describes, for ticks.
    fn style_change(&self, call: &Call) -> Option<Change> {
        let arg = call.arg.as_ref();
        match call.name.as_str() {
            "WIDTH" => int(arg).map(|w| Change::Width(w.max(0) as u32)),
            "LINECOLOUR" => colour(arg).map(Change::Line),
            "FILLCOLOUR" => colour(arg).map(Change::Fill),
            "TEXTCOLOUR" => colour(arg).map(Change::TextColour),
            "PATTERN" => int(arg).map(|n| Change::Pattern(n.max(0) as usize)),
            "JOIN" => join(arg).map(Change::Join),
            "STARTCAP" => cap(arg).map(Change::StartCap),
            "ENDCAP" => cap(arg).map(Change::EndCap),
            "WINDING" => call.str().map(|s| Change::EvenOdd(s == "EvenOdd")),
            "FONT" => call.str().map(|s| Change::Font(s.into())),
            "FONTSIZE" => int(arg).map(|n| Change::FontSize(n.max(0) as u32 * POINT)),
            _ => None,
        }
    }
}

impl MenuHost for Editor {
    fn known(&self, calls: &[Call]) -> bool {
        calls.iter().all(|c| find(&c.name).is_some())
    }

    fn ticked(&self, calls: &[Call]) -> bool {
        let [call] = calls else {
            return false;
        };
        match call.name.as_str() {
            "TOOL" => call.str().and_then(Tool::by_name) == Some(self.tool),
            "EDITPATH" => self.editing.is_some(),
            "LAYER" => call.int() == Some(i64::from(self.layers.current)),
            "LAYERSHOW" => call
                .int()
                .and_then(|n| u8::try_from(n).ok())
                .is_some_and(|n| !self.layers.get(n).hidden),
            "LAYERLOCK" => call
                .int()
                .and_then(|n| u8::try_from(n).ok())
                .is_some_and(|n| self.layers.get(n).locked),
            "GRIDSHOW" => self.options.grid_shown,
            "GRIDLOCK" => self.options.grid_locked,
            "GRIDSPACING" => call.str().is_some_and(|t| t == self.grid_spacing_text()),
            "GRIDDIV" => call.int() == Some(i64::from(self.options.grid_divisions)),
            "RULERS" => self.rulers,
            "LIBPANE" => self.library_pane,
            "UNITS" => call.str().and_then(Unit::parse) == Some(self.units),
            "PAPER" => call.str().and_then(paper_size) == Some(self.options.paper),
            "LANDSCAPE" => self.options.landscape,
            "ZOOM" => call.str().and_then(ratio) == Some(self.view.zoom),
            _ => self.style_change(call).is_some_and(|c| self.style.has(&c)),
        }
    }

    fn shortcut(&self, calls: &[Call]) -> Option<String> {
        self.config.keys.key_for(calls).map(|s| s.label())
    }

    fn help(&self, calls: &[Call]) -> Option<String> {
        calls
            .first()
            .and_then(|c| find(&c.name))
            .map(|c| c.help.to_string())
    }

    fn dynamic(&self, name: &str) -> Option<MenuDef> {
        if name == "LAYERS" {
            return Some(self.layers_menu());
        }
        if name == "LIBRARY" {
            return Some(self.library_menu());
        }
        if let Some(i) = name.strip_prefix("LIB").and_then(|i| i.parse().ok()) {
            return self.library_object_menu(i);
        }
        let n: u8 = name.strip_prefix("LAYER")?.parse().ok()?;
        let entry = |label: &str, command: &str| Entry {
            label: label.into(),
            command: Some(vec![Call::new(command).with(i64::from(n))]),
            submenu: None,
            separator_after: false,
        };
        Some(MenuDef {
            title: self.layers.name(n),
            entries: vec![
                entry("Show", "LAYERSHOW"),
                entry("Lock", "LAYERLOCK"),
                entry("Rename...", "LAYERNAME"),
                entry("Move selection here", "TOLAYER"),
            ],
        })
    }
}

impl Editor {
    fn layers_menu(&self) -> MenuDef {
        let mut entries: Vec<Entry> = self
            .layers
            .listed(&self.doc.drawing)
            .into_iter()
            .map(|n| Entry {
                label: format!("{n:>2}  {}", self.layers.name(n)),
                command: Some(vec![Call::new("LAYER").with(i64::from(n))]),
                submenu: Some(Submenu::Dynamic(format!("LAYER{n}"))),
                separator_after: false,
            })
            .collect();
        if let Some(last) = entries.last_mut() {
            last.separator_after = true;
        }
        for (label, command) in [("New layer", "LAYERNEW"), ("Show all", "LAYERSHOWALL")] {
            entries.push(Entry {
                label: label.into(),
                command: Some(vec![Call::new(command)]),
                submenu: None,
                separator_after: false,
            });
        }
        MenuDef {
            title: "Layers".into(),
            entries,
        }
    }

    /// The layer a layer command names.
    fn layer_arg(&mut self, call: &Call) -> Result<u8, Action> {
        match call.int().and_then(|n| u8::try_from(n).ok()) {
            Some(n) if n < layers::COUNT => Ok(n),
            _ => Err(self.say(format!("{} needs a layer from 0 to 31", call.name))),
        }
    }
}

fn int(arg: Option<&Arg>) -> Option<i64> {
    match arg {
        Some(Arg::Int(n)) => Some(*n),
        _ => None,
    }
}

fn colour(arg: Option<&Arg>) -> Option<Colour> {
    match arg {
        Some(Arg::Int(rgb)) => {
            let [_, _, _, _, _, r, g, b] = rgb.to_be_bytes();
            Some(Colour::rgb(r, g, b))
        }
        Some(Arg::Str(s)) if s.eq_ignore_ascii_case("none") => Some(Colour::NONE),
        _ => None,
    }
}

fn join(arg: Option<&Arg>) -> Option<Join> {
    match arg {
        Some(Arg::Str(s)) => match s.as_str() {
            "Mitred" => Some(Join::Mitred),
            "Round" => Some(Join::Round),
            "Bevelled" => Some(Join::Bevelled),
            _ => None,
        },
        _ => None,
    }
}

fn cap(arg: Option<&Arg>) -> Option<Cap> {
    match arg {
        Some(Arg::Str(s)) => match s.as_str() {
            "Butt" => Some(Cap::Butt),
            "Round" => Some(Cap::Round),
            "Square" => Some(Cap::Square),
            "Triangle" => Some(Cap::Triangle),
            _ => None,
        },
        _ => None,
    }
}

/// `"A4"` as 4.
fn paper_size(s: &str) -> Option<u8> {
    s.strip_prefix('A')?.parse().ok().filter(|&n| n <= 5)
}

/// `"2:1"` as `(2, 1)`.
fn ratio(s: &str) -> Option<(u32, u32)> {
    let (a, b) = s.split_once(':')?;
    let (a, b) = (a.trim().parse().ok()?, b.trim().parse().ok()?);
    (a > 0 && b > 0).then_some((a, b))
}

/// Applies a style command to the defaults and the selection.
fn style_cmd(
    ed: &mut Editor,
    call: &Call,
    parse: impl Fn(Option<&Arg>) -> Option<Change>,
) -> Action {
    let Some(change) = parse(call.arg.as_ref()) else {
        return ed.say(format!("Bad argument for {call}"));
    };
    ed.style.apply(&change);
    if ed.selection.is_empty() {
        return Action::Redraw;
    }
    let selected = ed.selection.clone();
    let config = Rc::clone(&ed.config);
    let had_table = ed.doc.drawing.fonts().is_some();
    ed.doc.edit(|d| {
        let font = match &change {
            Change::Font(name) => style::font_number(d, name),
            _ => 0,
        };
        let table = d.fonts().cloned();
        for &i in &selected {
            let o = &mut d.objects[i];
            style::change_object(o, &change, font);
            edit::rebox(o, &config.typeface(), table.as_ref());
        }
    });
    if !had_table && ed.doc.drawing.fonts().is_some() {
        ed.selection.iter_mut().for_each(|i| *i += 1);
    }
    Action::Redraw
}

fn copy(ed: &mut Editor, _: &Call) -> Action {
    if ed.selection.is_empty() {
        return ed.say("Nothing selected");
    }
    let mut selected = ed.selection.clone();
    selected.sort_unstable();
    let offset = mm(5);
    let start = ed.doc.drawing.objects.len();
    ed.doc.edit(|d| {
        for &i in &selected {
            let mut o = d.objects[i].clone();
            edit::translate(&mut o, offset, -offset);
            d.objects.push(o);
        }
    });
    ed.selection = (start..start + selected.len()).collect();
    Action::Redraw
}

fn delete(ed: &mut Editor, _: &Call) -> Action {
    if ed.editing.is_some() {
        let element = ed.chosen_element();
        return ed.change_path(|p| {
            let e = element?;
            let kept = e.saturating_sub(1);
            points::delete_point(p, e)
                .then(|| PointRef::anchor(p, kept).or_else(|| PointRef::anchor(p, 0)))
                .flatten()
        });
    }
    if ed.selection.is_empty() {
        return ed.say("Nothing selected");
    }
    let selected = std::mem::take(&mut ed.selection);
    ed.doc.edit(|d| {
        let mut i = 0;
        d.objects.retain(|_| {
            i += 1;
            !selected.contains(&(i - 1))
        });
    });
    Action::Redraw
}

/// Takes the selected objects out of the drawing, in drawing order.
fn take_selected(objects: &mut Vec<Object>, selected: &[usize]) -> Vec<Object> {
    let mut taken = Vec::new();
    let mut kept = Vec::new();
    for (i, o) in objects.drain(..).enumerate() {
        if selected.contains(&i) {
            taken.push(o);
        } else {
            kept.push(o);
        }
    }
    *objects = kept;
    taken
}

fn group(ed: &mut Editor, _: &Call) -> Action {
    if ed.selection.len() < 2 {
        return ed.say("Select two or more objects to group");
    }
    let selected = std::mem::take(&mut ed.selection);
    let at = selected.iter().max().copied().unwrap_or(0) + 1 - selected.len();
    ed.doc.edit(|d| {
        let members = take_selected(&mut d.objects, &selected);
        d.objects.insert(at, edit::group(members));
    });
    ed.selection = vec![at];
    Action::Redraw
}

fn ungroup(ed: &mut Editor, _: &Call) -> Action {
    let mut selected = ed.selection.clone();
    selected.sort_unstable();
    let groups: Vec<usize> = selected
        .into_iter()
        .filter(|&i| matches!(ed.doc.drawing.objects[i], Object::Group(_)))
        .collect();
    if groups.is_empty() {
        return ed.say("No group selected");
    }
    let mut new_selection = Vec::new();
    ed.doc.edit(|d| {
        for &g in groups.iter().rev() {
            let Object::Group(group) = d.objects.remove(g) else {
                unreachable!("filtered to groups")
            };
            let n = group.objects.len();
            d.objects.splice(g..g, group.objects);
            new_selection
                .iter_mut()
                .for_each(|i: &mut usize| *i += n - 1);
            new_selection.extend(g..g + n);
        }
    });
    new_selection.sort_unstable();
    ed.selection = new_selection;
    Action::Redraw
}

fn restack(ed: &mut Editor, front: bool) -> Action {
    if ed.selection.is_empty() {
        return ed.say("Nothing selected");
    }
    let selected = std::mem::take(&mut ed.selection);
    let mut range = 0..0;
    ed.doc.edit(|d| {
        let moved = take_selected(&mut d.objects, &selected);
        let at = if front {
            d.objects.len()
        } else {
            d.objects
                .iter()
                .position(edit::selectable)
                .unwrap_or(d.objects.len())
        };
        range = at..at + moved.len();
        d.objects.splice(at..at, moved);
    });
    ed.selection = range.collect();
    Action::Redraw
}

/// Scales the selection about its centre by `f`.
fn magnify_selection(ed: &mut Editor, f: f64) -> Action {
    let Some(b) = ed.selection_box() else {
        return ed.say("Nothing selected");
    };
    let s = Scale {
        anchor: centre(b),
        sx: f,
        sy: f,
    };
    let selected = ed.selection.clone();
    let config = Rc::clone(&ed.config);
    ed.doc.edit(|d| {
        let table = d.fonts().cloned();
        for &i in &selected {
            edit::scale(&mut d.objects[i], &s);
            edit::rebox(&mut d.objects[i], &config.typeface(), table.as_ref());
        }
    });
    Action::Redraw
}

/// The middle of `b`, which rotation and mirroring keep in place.
pub(super) fn centre(b: Bbox) -> Point {
    Point::new((b.x0 + b.x1) / 2, (b.y0 + b.y1) / 2)
}

#[cfg(test)]
mod tests {
    use super::super::{run_str, test_editor};
    use super::*;
    use crate::drawfile::Path;

    /// An editor holding `n` rectangles side by side, nothing selected.
    fn with_rectangles(n: usize) -> Editor {
        let mut ed = test_editor();
        ed.doc.edit(|d| {
            for i in 0..n as i32 {
                let a = Point::new(i * 20_000, 0);
                let b = Point::new(i * 20_000 + 10_000, 10_000);
                d.objects
                    .push(Object::Path(ed_style().path(edit::rectangle(a, b))));
            }
        });
        ed
    }

    fn ed_style() -> style::Style {
        style::Style::default()
    }

    fn path(ed: &Editor, i: usize) -> &Path {
        match &ed.doc.drawing.objects[i] {
            Object::Path(p) => p,
            o => panic!("object {i} is {o:?}"),
        }
    }

    #[test]
    fn every_bundled_menu_entry_is_implemented() {
        let ed = test_editor();
        for name in ed.config.menus.names() {
            let def = ed.config.menus.get(name).expect("named menu");
            for e in &def.entries {
                if let Some(calls) = &e.command {
                    assert!(ed.known(calls), "{name}: {}", wimp::command::render(calls));
                }
            }
        }
        for (stroke, calls) in ed.config.keys.bindings() {
            assert!(ed.known(calls), "key {stroke}");
        }
    }

    #[test]
    fn style_commands_change_defaults_and_selection() {
        let mut ed = with_rectangles(2);
        ed.selection = vec![1];
        type Check = fn(&Path) -> bool;
        let cases: [(&str, Check); 7] = [
            ("FILLCOLOUR &DD0000", |p: &Path| {
                p.fill == Colour::rgb(0xDD, 0, 0)
            }),
            ("LINECOLOUR \"none\"", |p: &Path| p.outline == Colour::NONE),
            ("WIDTH 1280", |p: &Path| p.width == 1280),
            ("JOIN \"Round\"", |p: &Path| p.join() == Join::Round),
            ("ENDCAP \"Triangle\"", |p: &Path| {
                p.end_cap() == Cap::Triangle
            }),
            ("WINDING \"EvenOdd\"", |p: &Path| p.even_odd()),
            ("PATTERN 2", |p: &Path| p.dash.is_some()),
        ];
        for (src, changed) in cases {
            run_str(&mut ed, src);
            assert!(changed(path(&ed, 1)), "{src} changes the selection");
            assert!(!changed(path(&ed, 0)), "{src} leaves others");
            let calls = wimp::command::parse(src).expect("parses");
            assert!(ed.ticked(&calls), "{src} is ticked");
        }
    }

    #[test]
    fn font_commands_keep_the_selection_on_text() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Text\"");
        ed.pending = Some(super::super::tools::Pending::Text {
            origin: Point::new(1000, 1000),
            text: b"ab".to_vec(),
        });
        ed.finish_pending();
        ed.selection = vec![1];
        run_str(&mut ed, "FONT \"Trinity.Bold\"");
        run_str(&mut ed, "FONTSIZE 24");
        let Object::Text(t) = &ed.doc.drawing.objects[1] else {
            panic!("text stays at 1: {:?}", ed.doc.drawing.objects)
        };
        let fonts = ed.doc.drawing.fonts().expect("font table");
        assert_eq!(fonts.name(t.font()), Some("Trinity.Bold"));
        assert_eq!(t.size, (24 * POINT, 24 * POINT));
        assert_eq!(ed.selection, vec![1]);
    }

    #[test]
    fn copy_delete_group_ungroup() {
        let mut ed = with_rectangles(3);
        ed.selection = vec![0, 2];
        run_str(&mut ed, "COPY");
        assert_eq!(ed.doc.drawing.objects.len(), 5);
        assert_eq!(ed.selection, vec![3, 4]);
        run_str(&mut ed, "DELETE");
        assert_eq!(ed.doc.drawing.objects.len(), 3);
        ed.selection = vec![0, 2];
        run_str(&mut ed, "GROUP");
        assert_eq!(ed.selection, vec![1]);
        assert!(matches!(&ed.doc.drawing.objects[1], Object::Group(g) if g.objects.len() == 2));
        assert_eq!(ed.doc.drawing.objects.len(), 2);
        run_str(&mut ed, "UNGROUP");
        assert_eq!(ed.doc.drawing.objects.len(), 3);
        assert_eq!(ed.selection, vec![1, 2]);
    }

    #[test]
    fn restacking() {
        let mut ed = with_rectangles(3);
        let x0 = |ed: &Editor, i| path(ed, i).bbox.x0;
        ed.selection = vec![0];
        run_str(&mut ed, "TOFRONT");
        assert_eq!((x0(&ed, 2), ed.selection.clone()), (0, vec![2]));
        run_str(&mut ed, "TOBACK");
        assert_eq!((x0(&ed, 0), ed.selection.clone()), (0, vec![0]));
    }

    #[test]
    fn flip_and_magnify_keep_the_centre() {
        let mut ed = with_rectangles(1);
        ed.selection = vec![0];
        let before = path(&ed, 0).bbox;
        run_str(&mut ed, "FLIP \"Horizontal\"");
        assert_eq!(path(&ed, 0).bbox, before);
        run_str(&mut ed, "MAGNIFY 200");
        let b = path(&ed, 0).bbox;
        assert_eq!((b.x1 - b.x0, centre(b)), (20_000, centre(before)));
    }

    #[test]
    fn rotate_turns_paths_and_text_about_the_selection_centre() {
        let mut ed = with_rectangles(1);
        ed.selection = vec![0];
        let before = path(&ed, 0).bbox;
        run_str(&mut ed, "ROTATE 90");
        let b = path(&ed, 0).bbox;
        assert_eq!(
            (b.x1 - b.x0, b.y1 - b.y0, centre(b)),
            (10_000, 10_000, centre(before))
        );
        run_str(&mut ed, "TOOL \"Text\"");
        ed.pending = Some(super::super::tools::Pending::Text {
            origin: Point::new(1000, 1000),
            text: b"ab".to_vec(),
        });
        ed.finish_pending();
        let last = ed.doc.drawing.objects.len() - 1;
        ed.selection = vec![last];
        run_str(&mut ed, "ROTATE -90");
        let Object::Text(t) = &ed.doc.drawing.objects[last] else {
            panic!("text is last")
        };
        assert_eq!(
            t.transform.map(|m| m.0),
            Some([0, -0x10000, 0x10000, 0, 0, 0])
        );
        assert!(
            t.bbox.y1 - t.bbox.y0 > t.bbox.x1 - t.bbox.x0,
            "turned upright: {:?}",
            t.bbox
        );
    }

    #[test]
    fn rotate_without_an_angle_asks() {
        let mut ed = with_rectangles(1);
        ed.selection = vec![0];
        run_str(&mut ed, "ROTATE");
        "45".chars().for_each(|c| {
            ed.handle(wimp::input::Input::Char(c));
        });
        ed.handle(wimp::input::Input::Key(wimp::keymap::Stroke::plain(
            wimp::keymap::Key::Return,
        )));
        let b = path(&ed, 0).bbox;
        assert!(
            b.x1 - b.x0 > 14_000,
            "a square turned by 45 degrees is wider: {b:?}"
        );
    }

    #[test]
    fn mirrored_text_gets_a_matrix() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Text\"");
        ed.pending = Some(super::super::tools::Pending::Text {
            origin: Point::new(1000, 1000),
            text: b"ab".to_vec(),
        });
        ed.finish_pending();
        ed.selection = vec![1];
        run_str(&mut ed, "FLIP \"Horizontal\"");
        let Object::Text(t) = &ed.doc.drawing.objects[1] else {
            panic!("text stays at 1")
        };
        assert_eq!(t.transform.map(|m| m.0[0]), Some(-0x10000));
    }

    #[test]
    fn layers_take_new_objects_hide_and_lock() {
        let mut ed = with_rectangles(2);
        run_str(&mut ed, "LAYER 3");
        run_str(&mut ed, "TOOL \"Text\"");
        ed.pending = Some(super::super::tools::Pending::Text {
            origin: Point::new(1000, 1000),
            text: b"ab".to_vec(),
        });
        ed.finish_pending();
        let last = ed.doc.drawing.objects.len() - 1;
        assert_eq!(ed.doc.drawing.objects[last].layer(), 3);
        run_str(&mut ed, "TOOL \"Select\"");
        ed.selection = vec![1];
        run_str(&mut ed, "TOLAYER 5");
        assert_eq!(ed.doc.drawing.objects[1].layer(), 5);
        run_str(&mut ed, "LAYERSHOW 5");
        assert!(
            ed.selection.is_empty(),
            "hidden objects drop out of the selection"
        );
        run_str(&mut ed, "SELECTALL");
        assert!(!ed.selection.contains(&1));
        run_str(&mut ed, "LAYERLOCK 0");
        run_str(&mut ed, "SELECTALL");
        assert_eq!(ed.selection, vec![last], "only the text on layer 3 is free");
        let calls = wimp::command::parse("LAYERSHOW 5").expect("parses");
        assert!(!ed.ticked(&calls), "layer 5 is hidden");
        run_str(&mut ed, "LAYERSHOWALL");
        assert!(ed.ticked(&calls));
    }

    #[test]
    fn layers_menu_lists_used_and_named_layers() {
        let mut ed = with_rectangles(1);
        ed.selection = vec![0];
        run_str(&mut ed, "TOLAYER 4");
        run_str(&mut ed, "LAYERNAME 4");
        "Walls".chars().for_each(|c| {
            ed.handle(wimp::input::Input::Char(c));
        });
        ed.handle(wimp::input::Input::Key(wimp::keymap::Stroke::plain(
            wimp::keymap::Key::Return,
        )));
        let labels = |ed: &Editor| -> Vec<String> {
            ed.dynamic("LAYERS")
                .expect("layers menu")
                .entries
                .into_iter()
                .map(|e| e.label)
                .collect()
        };
        assert_eq!(labels(&ed)[1], " 4  Walls",);
        let sub = ed.dynamic("LAYER4").expect("layer submenu");
        assert_eq!(sub.entries.len(), 4);
        run_str(&mut ed, "LAYERNEW");
        assert_eq!(ed.layers.current, 1);
        assert_eq!(labels(&ed)[..2], [" 1  Layer 1", " 4  Walls"]);
    }

    #[test]
    fn layers_are_saved_with_the_drawing() {
        let path = std::env::temp_dir().join(format!("drawplus-layers-{},aff", std::process::id()));
        let mut ed = with_rectangles(2);
        ed.doc.path = Some(path.clone());
        ed.selection = vec![0];
        run_str(&mut ed, "TOLAYER 2");
        run_str(&mut ed, "LAYERSHOW 1");
        ed.selection = vec![1];
        run_str(&mut ed, "QUICKSAVE");
        assert_eq!(
            ed.selection,
            vec![3],
            "options and layer names went in front"
        );
        let again = Editor::open(path.clone(), Rc::clone(&ed.config)).expect("opens");
        std::fs::remove_file(&path).expect("cleanup");
        assert!(again.layers.get(1).hidden);
        let layers: Vec<u8> = again
            .doc
            .drawing
            .objects
            .iter()
            .filter(|o| edit::selectable(o))
            .map(Object::layer)
            .collect();
        assert_eq!(layers, [2, 0]);
    }

    #[test]
    fn zoom_and_bad_arguments() {
        let mut ed = test_editor();
        run_str(&mut ed, "ZOOM \"2:1\"");
        assert_eq!(ed.view.zoom, (2, 1));
        run_str(&mut ed, "ZOOM \"two\"");
        assert_eq!(ed.view.zoom, (2, 1));
        assert!(ed.message.is_some());
        let cases = ["WIDTH", "JOIN \"Wobbly\"", "PATTERN 9", "TOOL \"Brush\""];
        for src in cases {
            ed.message = None;
            run_str(&mut ed, src);
            assert!(ed.message.is_some(), "{src} complains");
        }
    }

    #[test]
    fn undo_clears_stale_selection() {
        let mut ed = with_rectangles(1);
        ed.selection = vec![0];
        run_str(&mut ed, "COPY");
        run_str(&mut ed, "UNDO");
        assert_eq!(ed.selection, Vec::<usize>::new());
    }
}
