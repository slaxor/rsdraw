// SPDX-License-Identifier: GPL-3.0-only
//! A window onto a drawing: furniture, toolbox, drawing area and status
//! line. Turns [`Input`] into edits and [`Action`]s for the front end,
//! and draws itself into a [`Canvas`].

mod closing;
mod commands;
mod files;
mod grid;
mod help;
mod libpane;
mod library;
mod pathedit;
#[cfg_attr(target_arch = "wasm32", path = "editor/print_web.rs")]
mod print;
mod prompt;
mod rulers;
mod scroll;
mod tools;

use std::borrow::Cow;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use tiny_skia::{Color, Pixmap};
use wimp::about::InfoBox;
use wimp::canvas::{Canvas, Rect};
use wimp::dialog::Dialog;
use wimp::filepicker::FilePicker;
use wimp::furniture::{self, Furniture, Layout, Part};
use wimp::input::{Button, Input};
use wimp::keymap::Stroke;
use wimp::palette::{BLACK, GREY1, GREY4, WHITE};
use wimp::popups::{MenuContext, MenuEvent, Popups};
use wimp::snapshot;

use crate::config::Config;
use crate::docsettings::DocSettings;
use crate::document::Document;
use crate::drawfile::{self, Bbox, Drawing, Object, Options, Point};
use crate::layers::Layers;
use crate::render;
use crate::style::Style;
use crate::units::Unit;
use crate::view::View;
use closing::Closing;
use prompt::Prompt;
use tools::{Drag, Pending, Tool};

const WINDOW_MENU: &str = "Draw.Window";
const PAPER_EDGE: u32 = 0x00AA_AAAA;
const OUTSIDE_PAPER: u32 = 0x00DD_DDDD;

/// What the windows have to do after an input was handled.
pub type Action = wimp::app::Action<Editor>;

/// One window onto a drawing.
pub struct Editor {
    doc: Document,
    config: Rc<Config>,
    view: View,
    layout: Layout,
    selection: Vec<usize>,
    /// The path whose points are being edited.
    editing: Option<pathedit::PathEdit>,
    tool: Tool,
    style: Style,
    drag: Option<Drag>,
    pending: Option<Pending>,
    popups: Popups,
    prompt: Option<Prompt>,
    closing: Option<Dialog<Closing>>,
    info: InfoBox,
    message: Option<String>,
    focused: bool,
    /// Paper, grid and zoom settings, saved in the file's options object.
    options: Options,
    /// Layer names, visibility and the current layer.
    layers: Layers,
    /// The file picker and what its file is for, while it is shown.
    picker: Option<(FilePicker, files::Purpose)>,
    /// The library object being placed.
    carrying: Option<library::Carry>,
    /// Units of the rulers and measurements.
    units: Unit,
    /// What the drawing keeps about itself, saved with it.
    doc_settings: DocSettings,
    rulers: bool,
    /// Shift is held: points go at multiples of 45 degrees.
    shift: bool,
    /// The pointer, in window pixels, while it is over the window.
    pointer: Option<(i32, i32)>,
    /// The library pane is shown.
    library_pane: bool,
    /// The first library object the pane shows.
    pane_top: usize,
    /// The library object a menu was opened over.
    menu_target: Option<String>,
    thumbs: libpane::Thumbs,
}

impl Editor {
    /// A window on a new, empty drawing.
    pub fn new(config: Rc<Config>) -> Editor {
        Editor::with_document(Document::default(), config)
    }

    /// A window on the Draw file at `path`.
    pub fn open(path: PathBuf, config: Rc<Config>) -> io::Result<Editor> {
        Ok(Editor::with_document(Document::open(path)?, config))
    }

    /// The window as [`wimp::app::View::snapshot`] kept it.
    pub fn restore(bytes: &[u8], config: Rc<Config>) -> Option<Editor> {
        let kept = snapshot::Document::parse(bytes)?;
        let drawing = drawfile::parse(&kept.bytes).ok()?;
        let doc = Document::kept(drawing, kept.path, kept.modified);
        Some(Editor::with_document(doc, config))
    }

    /// Still as it opened: a file opened from here takes its place.
    fn untouched(&self) -> bool {
        self.doc.path.is_none() && !self.doc.modified()
    }

    /// The Draw file at `path` in another window, or in this one while
    /// it is untouched; else this one saying why it cannot be opened.
    fn open_window(&mut self, path: PathBuf) -> Action {
        match Editor::open(path.clone(), Rc::clone(&self.config)) {
            Ok(editor) if self.untouched() => Action::Replace(Box::new(editor)),
            Ok(editor) => Action::Open(Box::new(editor)),
            Err(e) => self.say(format!("{}: {e}", path.display())),
        }
    }

    fn with_document(doc: Document, config: Rc<Config>) -> Editor {
        let settings = config.settings.borrow().clone();
        let options = doc.drawing.options().unwrap_or(settings.options);
        let mut view = View {
            zoom: options.zoom,
            ..View::default()
        };
        let paper = crate::view::paper(options.paper, options.landscape);
        view.left = paper.x0;
        view.top = paper.y1;
        if let Some(b) = crate::edit::union(&doc.drawing.objects) {
            view.top = view.top.min(b.y1 + crate::view::mm(10));
        }
        let layers = Layers::from_drawing(&doc.drawing);
        let doc_settings = DocSettings::from_drawing(&doc.drawing);
        Editor {
            picker: None,
            carrying: None,
            units: doc_settings.units.unwrap_or(settings.units),
            doc_settings,
            rulers: doc_settings.rulers.unwrap_or(settings.rulers),
            shift: false,
            pointer: None,
            library_pane: doc_settings.library.unwrap_or(settings.library),
            pane_top: 0,
            menu_target: None,
            thumbs: libpane::Thumbs::default(),
            layers,
            doc,
            config,
            view,
            layout: Layout { w: 640, h: 480 },
            selection: Vec::new(),
            editing: None,
            tool: Tool::Select,
            style: Style::default(),
            drag: None,
            pending: None,
            popups: Popups::default(),
            prompt: None,
            closing: None,
            info: InfoBox::default(),
            message: None,
            focused: true,
            options,
        }
    }

    /// The window title: file name, `*` when modified.
    pub fn title(&self) -> String {
        let name = self
            .doc
            .path
            .as_ref()
            .map_or_else(|| "<Untitled>".into(), |p| p.display().to_string());
        if self.doc.modified() {
            format!("{name} *")
        } else {
            name
        }
    }

    /// Help text: mouse, tools, keys and commands.
    pub fn help_text(config: &Config) -> String {
        help::text(config)
    }

    /// Tells whether Shift is held, which keeps new points and moves at
    /// multiples of 45 degrees.
    pub fn set_shift(&mut self, shift: bool) -> Action {
        if self.shift == shift {
            return Action::None;
        }
        self.shift = shift;
        match self.pointer {
            Some((x, y)) if !self.popups.is_open() => self.pointer_moved(x, y),
            _ => Action::None,
        }
    }

    /// Shows `msg` in the status line, e.g. a failure of the front end.
    pub fn report(&mut self, msg: impl Into<String>) {
        self.message = Some(msg.into());
    }

    /// Handles one input event.
    pub fn handle(&mut self, input: Input) -> Action {
        let bounds = Rect::new(0, 0, self.layout.w, self.layout.h);
        if let Some(action) = self.info.handle(input, bounds, &self.config.font) {
            return action;
        }
        if !matches!(input, Input::Resize { .. } | Input::Focus(_))
            && let Some(action) = self
                .closing_input(input)
                .or_else(|| self.picker_input(input))
        {
            return action;
        }
        match input {
            Input::Resize { w, h } => {
                self.layout = Layout { w, h };
                self.clamp_view();
                Action::Redraw
            }
            Input::Focus(f) => {
                self.focused = f;
                Action::Redraw
            }
            Input::CloseRequest => self.request_close(),
            Input::Press { x, y, button } => {
                self.message = None;
                self.press(x, y, button)
            }
            Input::Repeat { x, y, count } => self.repeat(x, y, count),
            Input::Release { .. } => self.release(),
            Input::Motion { x, y } => {
                self.pointer = Some((x, y));
                self.motion(x, y)
            }
            Input::Wheel(lines) => match self.pointer {
                Some((x, y)) if self.pane_rect().contains(x, y) => self.pane_scroll(-lines),
                _ => self.scroll_px(0, -lines * scroll::WHEEL_PX),
            },
            Input::Key(stroke) => {
                self.message = None;
                self.key(stroke)
            }
            Input::Char(c) => self.char(c),
        }
    }

    fn press(&mut self, x: i32, y: i32, button: Button) -> Action {
        if self.popups.is_open() {
            return self.with_menus(|popups, ctx| popups.press(x, y, button, ctx));
        }
        if let Some(field) = self.prompt_field()
            && button != Button::Menu
        {
            if field.contains(x, y) {
                return self.prompt_click(x, field);
            }
            self.prompt = None;
        }
        if button == Button::Menu {
            if let Some(action) = self.pane_menu(x, y) {
                return action;
            }
            return self.with_menus(|popups, ctx| popups.open(WINDOW_MENU, x, y, ctx));
        }
        if self.pane_rect().contains(x, y) {
            return self.pane_press(x, y);
        }
        if self.toolbox_rect().contains(x, y) {
            return self.toolbox_press(x, y);
        }
        if self.drawing_rect().contains(x, y) {
            return self.drawing_press(x, y, button);
        }
        let reverse = if button == Button::Adjust { -1 } else { 1 };
        match self.layout.hit(x, y) {
            Some(Part::Back) => Action::Back,
            Some(Part::Close) => self.request_close(),
            Some(Part::Toggle) => Action::ToggleSize,
            Some(Part::Title) => Action::Move,
            Some(Part::Resize) => Action::ResizeDrag,
            Some(Part::Up) => self.scroll_px(0, -reverse * scroll::ARROW_PX),
            Some(Part::Down) => self.scroll_px(0, reverse * scroll::ARROW_PX),
            Some(Part::Left) => self.scroll_px(-reverse * scroll::ARROW_PX, 0),
            Some(Part::Right) => self.scroll_px(reverse * scroll::ARROW_PX, 0),
            Some(Part::VWell) => self.well_press(true, x, y, reverse),
            Some(Part::HWell) => self.well_press(false, x, y, reverse),
            Some(Part::Work) | None => Action::None,
        }
    }

    fn motion(&mut self, x: i32, y: i32) -> Action {
        if self.popups.is_open() {
            return self.with_menus(|popups, ctx| popups.motion(x, y, ctx));
        }
        if let Some(Drag::Slider { vertical, grab }) = self.drag {
            return self.drag_slider(vertical, grab, x, y);
        }
        self.pointer_moved(x, y)
    }

    fn key(&mut self, stroke: Stroke) -> Action {
        if self.popups.is_open() && stroke == Stroke::plain(wimp::keymap::Key::Escape) {
            self.popups.close();
            return Action::Redraw;
        }
        if self.prompt.is_some() {
            return self.prompt_key(stroke);
        }
        if let Some(action) = self.pending_key(stroke) {
            return action;
        }
        let config = Rc::clone(&self.config);
        match config.keys.get(&stroke) {
            Some(calls) => self.run(calls),
            None => Action::None,
        }
    }

    /// Typing: the prompt, text being entered, or R and Shift-R turning
    /// a library object being placed.
    fn char(&mut self, c: char) -> Action {
        if self.prompt.is_some() {
            return self.prompt_char(c);
        }
        match (c, &self.carrying) {
            ('r', Some(_)) => self.turn(1),
            ('R', Some(_)) => self.turn(-1),
            _ => self.pending_char(c),
        }
    }

    /// Runs the popups with a menu context, then acts on what they report.
    fn with_menus(&mut self, act: impl FnOnce(&mut Popups, &MenuContext) -> MenuEvent) -> Action {
        let mut popups = std::mem::take(&mut self.popups);
        let config = Rc::clone(&self.config);
        let event = act(&mut popups, &self.menu_context(&config));
        let action = match event {
            MenuEvent::None => Action::None,
            MenuEvent::Redraw => Action::Redraw,
            MenuEvent::Run { calls, keep_open } => {
                let action = Action::Redraw.and(self.run(&calls));
                if keep_open {
                    popups.refresh(&self.menu_context(&config));
                }
                action
            }
        };
        self.popups = popups;
        action
    }

    fn menu_context<'a>(&'a self, config: &'a Config) -> MenuContext<'a> {
        MenuContext {
            menus: &config.menus,
            host: self,
            font: &config.font,
            bounds: Rect::new(0, 0, self.layout.w, self.layout.h),
        }
    }

    /// What the mouse does now, for the status line.
    fn hint(&self) -> &'static str {
        if self.carrying.is_some() {
            "Library: Select places, Adjust places another; R turns; Escape stops"
        } else if self.editing.is_some() {
            "Points: drag them; Adjust on a segment adds one; Delete removes; Escape ends"
        } else {
            self.tool.hint()
        }
    }

    /// Whether the user can pick `o`: selectable and on a layer that is
    /// shown and not locked.
    fn pickable(&self, o: &Object) -> bool {
        crate::edit::selectable(o) && self.layers.usable(o.layer())
    }

    /// The paper the options choose.
    fn paper(&self) -> Bbox {
        crate::view::paper(self.options.paper, self.options.landscape)
    }

    /// Saves to the document's file, with the current options.
    fn save(&mut self) -> Action {
        self.options.zoom = self.view.zoom;
        let mut drawing = std::mem::take(&mut self.doc.drawing);
        let added = self.store_settings(&mut drawing, &self.options);
        self.doc.drawing = drawing;
        for at in added.into_iter().flatten() {
            self.selection
                .iter_mut()
                .filter(|i| **i >= at)
                .for_each(|i| *i += 1);
        }
        match self.doc.save() {
            Ok(path) => self.handed_out(&path, format!("Saved {}", path.display())),
            Err(e) => self.say(format!("Not saved: {e}")),
        }
    }

    /// Writes `options`, the layers and the document's settings into
    /// `drawing`; where each went in, if it was added.
    fn store_settings(&self, drawing: &mut Drawing, options: &Options) -> [Option<usize>; 3] {
        [
            drawing.set_options(options),
            self.layers.store(drawing),
            self.doc_settings.store(drawing),
        ]
    }

    /// Says `done` about the file at `path` once it is handed out (in the
    /// browser: downloaded).
    fn handed_out(&mut self, path: &Path, done: String) -> Action {
        match wimp::store::download(path) {
            Ok(()) => self.say(done),
            Err(e) => self.say(format!("{done}, not downloaded: {e}")),
        }
    }

    fn say(&mut self, msg: impl Into<String>) -> Action {
        self.message = Some(msg.into());
        Action::Redraw
    }

    /// The drawing as currently shown: with a move or scale in progress
    /// applied and a shape being entered added.
    fn shown(&self) -> Cow<'_, Drawing> {
        let entering = self.pending_object();
        if !self.drag_moves_objects() && entering.is_none() && self.carrying.is_none() {
            return Cow::Borrowed(&self.doc.drawing);
        }
        let mut d = self.doc.drawing.clone();
        self.apply_drag(&mut d);
        if let Some(object) = entering {
            d.objects.push(object);
        }
        self.show_carried(&mut d);
        Cow::Owned(d)
    }

    // Geometry of the window's work area.

    fn inner(&self) -> Rect {
        self.layout.work_inner()
    }

    fn status_rect(&self) -> Rect {
        let i = self.inner();
        let h = self.config.font.height + 4;
        Rect::new(i.x, i.bottom() - h, i.w, h)
    }

    fn toolbox_rect(&self) -> Rect {
        let i = self.inner();
        Rect::new(i.x, i.y, tools::TOOLBOX_W, i.h - self.status_rect().h)
    }

    /// The drawing area, with the rulers and the toolbox around it.
    fn drawing_rect(&self) -> Rect {
        let i = self.inner();
        let t = self.toolbox_rect();
        let (left, top) = self.ruler_sizes();
        let right = self.pane_rect().x;
        Rect::new(
            t.right() + left,
            i.y + top,
            right - t.right() - left,
            t.h - top,
        )
    }

    /// The draw point under window pixel `x, y`.
    fn to_draw(&self, x: i32, y: i32) -> Point {
        let r = self.drawing_rect();
        self.view.to_draw(f64::from(x - r.x), f64::from(y - r.y))
    }

    /// The window pixel of draw point `p`.
    fn to_window(&self, p: Point) -> (i32, i32) {
        let r = self.drawing_rect();
        let (x, y) = self.view.to_px(p);
        (r.x + x.round() as i32, r.y + y.round() as i32)
    }

    /// The window rectangle covering `b`.
    fn window_box(&self, b: Bbox) -> Rect {
        let (x0, y0) = self.to_window(Point::new(b.x0, b.y1));
        let (x1, y1) = self.to_window(Point::new(b.x1, b.y0));
        Rect::new(x0, y0, (x1 - x0).max(1), (y1 - y0).max(1))
    }

    /// Draws the whole window.
    pub fn draw(&self, canvas: &mut Canvas) {
        let config = Rc::clone(&self.config);
        self.draw_drawing(canvas);
        self.draw_overlays(canvas);
        self.draw_toolbox(canvas);
        self.draw_rulers(canvas);
        self.draw_pane(canvas);
        self.draw_status(canvas);
        let (vertical, horizontal) = self.extents();
        let title = self.title();
        furniture::draw(
            canvas,
            &self.layout,
            &config.font,
            &Furniture {
                title: &title,
                focused: self.focused,
                vertical,
                horizontal,
            },
        );
        self.popups.draw(canvas, &config.font);
        self.draw_picker(canvas);
        self.draw_closing(canvas);
        let bounds = Rect::new(0, 0, self.layout.w, self.layout.h);
        self.info.draw(canvas, bounds, &self.config.font);
    }

    fn draw_drawing(&self, canvas: &mut Canvas) {
        let r = self.drawing_rect();
        let s = canvas.scale() as u32;
        let (w, h) = (r.w.max(1) as u32 * s, r.h.max(1) as u32 * s);
        let Some(mut pixmap) = Pixmap::new(w, h) else {
            return;
        };
        pixmap.fill(colour(OUTSIDE_PAPER));
        let paper = self.window_box(self.paper());
        let device = |v: i32| (v * s as i32) as f32;
        if let Some(rect) = tiny_skia::Rect::from_xywh(
            device(paper.x - r.x),
            device(paper.y - r.y),
            device(paper.w),
            device(paper.h),
        ) {
            let mut white = tiny_skia::Paint::default();
            white.set_color(Color::WHITE);
            pixmap.fill_rect(rect, &white, tiny_skia::Transform::identity(), None);
        }
        let typeface = self.config.typeface();
        render::render(
            &self.shown(),
            &typeface,
            &mut pixmap.as_mut(),
            self.view.device_transform(s),
            self.layers.hidden_mask(),
        );
        let mut rgb = vec![0; (w * h) as usize];
        render::to_rgb(pixmap.data(), &mut rgb);
        canvas.blit_device(r.x * s as i32, r.y * s as i32, w as i32, &rgb);
        frame_dotted(canvas, paper, PAPER_EDGE, r);
        if self.options.grid_shown {
            self.draw_grid(canvas, r);
        }
    }

    fn draw_status(&self, canvas: &mut Canvas) {
        let r = self.status_rect();
        canvas.fill(r, GREY1);
        canvas.fill(Rect::new(r.x, r.y, r.w, 1), GREY4);
        let config = Rc::clone(&self.config);
        let font = &config.font;
        let (x, y) = (r.x + 4, r.y + 3);
        if let (Some(p), Some(field)) = (&self.prompt, self.prompt_field()) {
            font.draw_str(canvas, x, y, &p.label(), BLACK);
            p.text.draw(canvas, field, font, true);
            return;
        }
        let help = self
            .popups
            .hover_help(&self.menu_context(&config))
            .or_else(|| self.drag_status())
            .or_else(|| self.message.clone())
            .unwrap_or_else(|| self.hint().into());
        font.draw_str(canvas, x, y, &help, BLACK);
        if let Some(measure) = self.measurement() {
            let w = font.str_width(&measure) + 8;
            let right = Rect::new(r.right() - w, r.y + 1, w, r.h - 1);
            canvas.fill(right, GREY1);
            canvas.fill(Rect::new(right.x, right.y, 1, right.h), GREY4);
            font.draw_str(canvas, right.x + 4, y, &measure, BLACK);
        }
    }
}

fn colour(rgb: u32) -> Color {
    let [_, r, g, b] = rgb.to_be_bytes();
    Color::from_rgba8(r, g, b, 255)
}

/// A dotted outline of `r`, clipped to `clip`.
fn frame_dotted(canvas: &mut Canvas, r: Rect, c: u32, clip: Rect) {
    let mut dot = |x: i32, y: i32| {
        if clip.contains(x, y) && (x + y) % 4 < 2 {
            canvas.put(x, y, c);
        }
    };
    for x in r.x..r.right() {
        dot(x, r.y);
        dot(x, r.bottom() - 1);
    }
    for y in r.y..r.bottom() {
        dot(r.x, y);
        dot(r.right() - 1, y);
    }
}

/// Black and white dashes around `r`, visible on any background.
fn frame_marching(canvas: &mut Canvas, r: Rect, clip: Rect) {
    let mut dot = |x: i32, y: i32, i: i32| {
        if clip.contains(x, y) {
            canvas.put(x, y, if (i / 3) % 2 == 0 { BLACK } else { WHITE });
        }
    };
    for x in r.x..r.right() {
        dot(x, r.y, x);
        dot(x, r.bottom() - 1, x);
    }
    for y in r.y..r.bottom() {
        dot(r.x, y, y);
        dot(r.right() - 1, y, y);
    }
}

/// An editor on `text` laid out for tests: 640 x 480, empty drawing.
#[cfg(test)]
fn test_editor() -> Editor {
    let mut ed = Editor::new(Rc::new(Config::builtin()));
    ed.handle(Input::Resize { w: 640, h: 480 });
    ed
}

#[cfg(test)]
fn run_str(ed: &mut Editor, src: &str) -> Action {
    ed.run(&wimp::command::parse(src).expect("valid command"))
}

/// The editor as one of the windows [`wimp::frontend::run`] shows.
impl wimp::app::View for Editor {
    fn handle(&mut self, input: Input) -> Action {
        Editor::handle(self, input)
    }

    fn draw(&self, canvas: &mut Canvas) {
        Editor::draw(self, canvas);
    }

    fn title(&self) -> String {
        Editor::title(self)
    }

    fn report(&mut self, message: String) {
        Editor::report(self, message);
    }

    fn modifiers(&mut self, shift: bool, _ctrl: bool) -> Action {
        self.set_shift(shift)
    }

    fn new_window(&mut self) -> Option<Editor> {
        Some(Editor::new(Rc::clone(&self.config)))
    }

    /// A drawing another application hands over, a file manager's double
    /// click: in this window while it is untouched, else in a new one.
    fn open_file(&mut self, path: &Path) -> Action {
        self.open_window(path.to_owned())
    }

    /// The drawing changed elsewhere, with its paper, grid, layers and
    /// settings; the window keeps its file, zoom and selection.
    fn absorb(&mut self, snapshot: &[u8]) -> bool {
        let Some(drawing) =
            snapshot::Document::parse(snapshot).and_then(|kept| drawfile::parse(&kept.bytes).ok())
        else {
            return false;
        };
        let options = drawing.options().unwrap_or(self.options);
        let mut current = self.doc.drawing.clone();
        self.store_settings(&mut current, &options);
        if current == drawing {
            return true;
        }
        self.options = Options {
            zoom: self.view.zoom,
            ..options
        };
        self.layers = Layers::from_drawing(&drawing);
        self.doc_settings = DocSettings::from_drawing(&drawing);
        let count = drawing.objects.len();
        self.doc.edit(|d| *d = drawing);
        self.selection.retain(|&i| i < count);
        if self.editing.as_ref().is_some_and(|e| e.object >= count) {
            self.editing = None;
        }
        true
    }

    /// The open file picker lists `dir` once a shared session's host
    /// lent its files.
    fn files_arrived(&mut self, dir: &Path) -> Action {
        if let Some((picker, _)) = &mut self.picker {
            picker.files_arrived(dir);
        }
        Action::None
    }

    /// The drawing as it would be saved, unsaved changes included.
    fn snapshot(&self) -> Option<Vec<u8>> {
        let mut drawing = self.doc.drawing.clone();
        let options = Options {
            zoom: self.view.zoom,
            ..self.options
        };
        self.store_settings(&mut drawing, &options);
        let kept = snapshot::Document {
            path: self.doc.path.clone(),
            modified: self.doc.modified(),
            bytes: drawfile::write(&drawing),
        };
        Some(kept.to_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit;
    use crate::style::Style;

    #[test]
    fn title_marks_modified() {
        let mut ed = test_editor();
        assert_eq!(ed.title(), "<Untitled>");
        ed.doc.path = Some("/tmp/a,aff".into());
        ed.doc.edit(|_| {});
        assert_eq!(ed.title(), "/tmp/a,aff *");
    }

    #[test]
    fn snapshots_bring_windows_back() {
        let square = edit::rectangle(Point::new(0, 0), Point::new(1000, 1000));
        let cases = [
            (None, false),
            (Some("/home/a,aff"), false),
            (None, true),
            (Some("/home/b,aff"), true),
        ];
        for (path, modified) in cases {
            let mut ed = test_editor();
            ed.doc.path = path.map(PathBuf::from);
            if modified {
                let object = Object::Path(Style::default().path(square.clone()));
                ed.doc.edit(|d| d.objects.push(object));
                run_str(&mut ed, "ZOOM \"2:1\"");
            }
            let kept = wimp::app::View::snapshot(&ed).expect("a snapshot");
            let back = Editor::restore(&kept, Rc::clone(&ed.config)).expect("restored");
            let label = format!("{path:?}, modified {modified}");
            assert_eq!(back.title(), ed.title(), "{label}");
            assert_eq!(back.view.zoom, ed.view.zoom, "{label}");
            assert_eq!(wimp::app::View::snapshot(&back), Some(kept), "{label}");
        }
    }

    #[test]
    fn absorbing_takes_the_drawing_and_keeps_the_file() {
        let square = edit::rectangle(Point::new(0, 0), Point::new(1000, 1000));
        let mut other = test_editor();
        let object = Object::Path(Style::default().path(square));
        other.doc.edit(|d| d.objects.push(object));
        let changed = wimp::app::View::snapshot(&other).expect("a snapshot");
        let cases = [
            (
                "same",
                wimp::app::View::snapshot(&test_editor()).expect("a snapshot"),
                true,
                false,
            ),
            ("changed", changed, true, true),
            ("garbage", b"not a snapshot".to_vec(), false, false),
        ];
        for (label, snapshot, absorbs, modifies) in cases {
            let mut ed = test_editor();
            ed.doc.path = Some(PathBuf::from("/home/mine,aff"));
            assert_eq!(
                wimp::app::View::absorb(&mut ed, &snapshot),
                absorbs,
                "{label}"
            );
            assert_eq!(ed.doc.modified(), modifies, "{label}");
            assert!(ed.title().starts_with("/home/mine,aff"), "{label}");
        }
    }

    #[test]
    fn furniture_clicks() {
        let press = |x, y| Input::Press {
            x,
            y,
            button: Button::Select,
        };
        let cases = [
            (press(5, 5), Action::Back),
            (press(30, 5), Action::Close),
            (press(630, 5), Action::ToggleSize),
            (press(300, 10), Action::Move),
            (press(630, 470), Action::ResizeDrag),
            (Input::CloseRequest, Action::Close),
        ];
        for (input, want) in cases {
            assert_eq!(test_editor().handle(input), want, "{input:?}");
        }
    }

    #[test]
    fn draws_without_panicking_at_both_scales() {
        let mut ed = test_editor();
        run_str(&mut ed, "GRIDSHOW");
        assert!(ed.options.grid_shown);
        for scale in [1, 2] {
            let (w, h) = (640 * scale, 480 * scale);
            let mut px = vec![0u32; (w * h) as usize];
            let mut canvas = Canvas::scaled(&mut px, w, h, scale);
            ed.draw(&mut canvas);
            assert!(px.contains(&0x00FF_FFFF), "paper is white at scale {scale}");
        }
    }
}
