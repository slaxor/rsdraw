// SPDX-License-Identifier: GPL-3.0-only
//! Files through wimp's file picker, drawn over the window: drawings to
//! open and save, libraries to load and save.

use std::path::{Path, PathBuf};

use wimp::canvas::{Canvas, Rect};
use wimp::filepicker::{FilePicker, PickEvent};
use wimp::filetype::Kind;
use wimp::input::Input;

use super::{Action, Editor};
use crate::drawfile;
use crate::library::{self, Library};
use crate::{pdf, svg};

/// What the chosen file is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Purpose {
    Save,
    Open,
    LoadLibrary,
    SaveLibrary,
    ExportSvg,
    ExportPdf,
    /// Save, then close the window: the answer to the closing box.
    SaveAndClose,
}

impl Editor {
    /// Shows the picker for saving under a new name.
    pub(super) fn pick_save(&mut self) -> Action {
        self.pick_save_for(Purpose::Save)
    }

    /// Shows the picker for saving under a new name, for `purpose`.
    pub(super) fn pick_save_for(&mut self, purpose: Purpose) -> Action {
        let picker = FilePicker::save(self.doc.path.as_deref());
        self.show_picker(picker.typed(drawfile::FILETYPE, "DrawFile"), purpose)
    }

    /// Shows the picker for opening a file in a new window.
    pub(super) fn pick_open(&mut self) -> Action {
        let picker =
            FilePicker::open(self.doc.path.as_deref()).only(&[Kind::Type(drawfile::FILETYPE)]);
        self.show_picker(picker, Purpose::Open)
    }

    /// Shows the picker for a library file to use instead.
    pub(super) fn pick_library_load(&mut self) -> Action {
        let current = self.config.library.borrow().path.clone();
        let picker = FilePicker::open(current.as_deref()).only(&[Kind::Type(library::FILETYPE)]);
        self.show_picker(picker, Purpose::LoadLibrary)
    }

    /// Shows the picker for saving the library to another file, which it
    /// is then kept in.
    pub(super) fn pick_library_save(&mut self) -> Action {
        let current = self.config.library.borrow().path.clone();
        let picker = FilePicker::save(current.as_deref()).typed(library::FILETYPE, "Library");
        self.show_picker(picker, Purpose::SaveLibrary)
    }

    /// Shows the picker for an SVG or PDF file, named after the drawing.
    pub(super) fn pick_export(&mut self, purpose: Purpose) -> Action {
        let path = self
            .doc
            .path
            .clone()
            .unwrap_or_else(|| PathBuf::from("Drawing"));
        let extension = if purpose == Purpose::ExportPdf {
            "pdf"
        } else {
            "svg"
        };
        let picker = FilePicker::save(Some(&export_name(&path, extension)))
            .only(&[Kind::Extension(extension)]);
        self.show_picker(picker, purpose)
    }

    /// The shown layers as a PDF of the paper.
    pub(super) fn pdf(&self) -> Vec<u8> {
        let typeface = self.config.typeface();
        let hidden = self.layers.hidden_mask();
        pdf::export(&self.doc.drawing, &typeface, hidden, self.paper())
    }

    fn show_picker(&mut self, picker: FilePicker, purpose: Purpose) -> Action {
        self.prompt = None;
        self.picker = Some((picker, purpose));
        Action::Redraw
    }

    /// Input while the picker is open; `None` when it is not.
    pub(super) fn picker_input(&mut self, input: Input) -> Option<Action> {
        let (picker, purpose) = self.picker.as_mut()?;
        let purpose = *purpose;
        let bounds = Rect::new(0, 0, self.layout.w, self.layout.h);
        Some(match picker.handle(input, bounds, &self.config.font) {
            PickEvent::None => Action::None,
            PickEvent::Redraw => Action::Redraw,
            PickEvent::Cancelled => {
                self.picker = None;
                Action::Redraw
            }
            PickEvent::Chosen(path) => {
                self.picker = None;
                Action::Redraw.and(self.picked(purpose, path))
            }
        })
    }

    fn picked(&mut self, purpose: Purpose, path: PathBuf) -> Action {
        match purpose {
            Purpose::Open => self.open_window(path),
            Purpose::Save => {
                self.doc.path = Some(path);
                self.save()
            }
            Purpose::SaveAndClose => {
                self.doc.path = Some(path);
                self.save_and_close()
            }
            Purpose::LoadLibrary => match Library::load(&path) {
                Ok(loaded) => {
                    let count = loaded.names().len();
                    self.carrying = None;
                    self.config.library.replace(loaded);
                    self.pane_top = 0;
                    self.say(format!("Library {}: {count} objects", path.display()));
                    Action::RedrawAll
                }
                Err(e) => self.say(format!("{}: {e}", path.display())),
            },
            Purpose::ExportSvg | Purpose::ExportPdf => {
                let bytes = if purpose == Purpose::ExportPdf {
                    self.pdf()
                } else {
                    let typeface = self.config.typeface();
                    let hidden = self.layers.hidden_mask();
                    svg::export(&self.doc.drawing, &typeface, hidden).into_bytes()
                };
                match wimp::store::write(&path, bytes) {
                    Ok(()) => self.handed_out(&path, format!("Exported {}", path.display())),
                    Err(e) => self.say(format!("{}: {e}", path.display())),
                }
            }
            Purpose::SaveLibrary => {
                self.config.library.borrow_mut().path = Some(path.clone());
                let saved = self.config.library.borrow().save();
                match saved {
                    Ok(()) => {
                        self.handed_out(&path, format!("Library saved to {}", path.display()))
                    }
                    Err(e) => self.say(format!("{}: {e}", path.display())),
                };
                Action::RedrawAll
            }
        }
    }

    pub(super) fn draw_picker(&self, canvas: &mut Canvas) {
        if let Some((picker, _)) = &self.picker {
            let bounds = Rect::new(0, 0, self.layout.w, self.layout.h);
            picker.draw(canvas, bounds, &self.config.font);
        }
    }
}

/// `path` with its `,xxx` filetype suffix replaced by `.extension`.
fn export_name(path: &Path, extension: &str) -> PathBuf {
    let typed = wimp::filetype::of(path).is_some();
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let stem = match name.rsplit_once(',') {
        Some((stem, _)) if typed => stem,
        _ => name.as_str(),
    };
    path.with_file_name(format!("{stem}.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::super::{run_str, test_editor};
    use super::*;
    use wimp::keymap::{Key, Stroke};

    fn typed(ed: &mut Editor, s: &str) {
        s.chars().for_each(|c| {
            ed.handle(Input::Char(c));
        });
    }

    fn enter(ed: &mut Editor) -> Action {
        ed.handle(Input::Key(Stroke::plain(Key::Return)))
    }

    #[test]
    fn save_writes_the_file_and_names_the_window() {
        let typed_name = std::env::temp_dir().join(format!("drawplus-pick-{}", std::process::id()));
        let path = wimp::filetype::with(&typed_name, drawfile::FILETYPE);
        let mut ed = test_editor();
        run_str(&mut ed, "QUICKSAVE");
        let (picker, _) = ed
            .picker
            .as_ref()
            .expect("untitled drawings ask for a name");
        assert_eq!(picker.name(), "DrawFile");
        ed.handle(Input::Key(Stroke {
            key: Key::Char('u'),
            ctrl: true,
            shift: false,
        }));
        typed(&mut ed, &typed_name.display().to_string());
        enter(&mut ed);
        assert!(ed.picker.is_none());
        assert!(path.is_file());
        std::fs::remove_file(&path).expect("cleanup");
        assert_eq!(ed.title(), typed_name.display().to_string());
    }

    #[test]
    fn files_handed_over_open_like_the_open_command() {
        let path = std::env::temp_dir().join(format!("drawplus-handed-{},aff", std::process::id()));
        let empty = crate::drawfile::write(&crate::drawfile::Drawing::default());
        std::fs::write(&path, empty).expect("temp file");
        for modified in [false, true] {
            let mut ed = test_editor();
            if modified {
                ed.doc.edit(|_| {});
            }
            let window = match (modified, wimp::app::View::open_file(&mut ed, &path)) {
                (false, Action::Replace(window)) | (true, Action::Open(window)) => window,
                (_, other) => panic!("modified {modified}: {other:?}"),
            };
            assert_eq!(window.title(), wimp::filetype::shown_path(&path));
        }
        std::fs::remove_file(&path).expect("cleanup");
    }

    #[test]
    fn open_replaces_untouched_windows_and_escape_cancels() {
        let path = std::env::temp_dir().join(format!("drawplus-open-{},aff", std::process::id()));
        let empty = crate::drawfile::write(&crate::drawfile::Drawing::default());
        std::fs::write(&path, empty).expect("temp file");
        for modified in [false, true] {
            let mut ed = test_editor();
            if modified {
                ed.doc.edit(|_| {});
            }
            run_str(&mut ed, "OPEN");
            typed(&mut ed, &path.display().to_string());
            let window = match (modified, enter(&mut ed)) {
                (false, Action::Replace(window)) | (true, Action::Open(window)) => window,
                (_, other) => panic!("modified {modified}: {other:?}"),
            };
            assert_eq!(window.title(), wimp::filetype::shown_path(&path));
        }
        std::fs::remove_file(&path).expect("cleanup");
        let mut ed = test_editor();
        run_str(&mut ed, "SAVE");
        ed.handle(Input::Key(Stroke::plain(Key::Escape)));
        assert!(ed.picker.is_none());
    }

    #[test]
    fn draws_the_picker_over_the_window() {
        let mut ed = test_editor();
        run_str(&mut ed, "OPEN");
        let mut px = vec![0u32; 640 * 480];
        let mut canvas = Canvas::new(&mut px, 640, 480);
        ed.draw(&mut canvas);
        assert!(px.contains(&wimp::palette::DARK_BLUE) || px.contains(&wimp::palette::CREAM));
    }

    #[test]
    fn exports_are_named_after_the_drawing() {
        let cases = [
            ("dir/pic,aff", "svg", "dir/pic.svg"),
            ("pic", "pdf", "pic.pdf"),
            ("a,b", "svg", "a,b.svg"),
            ("a.b,aff", "pdf", "a.b.pdf"),
        ];
        for (drawing, extension, want) in cases {
            let got = export_name(Path::new(drawing), extension);
            assert_eq!(got, PathBuf::from(want));
        }
    }

    #[test]
    fn export_writes_svg() {
        let path = std::env::temp_dir().join(format!("drawplus-export-{}.svg", std::process::id()));
        let mut ed = test_editor();
        run_str(&mut ed, "EXPORTSVG");
        ed.handle(Input::Key(Stroke {
            key: Key::Char('u'),
            ctrl: true,
            shift: false,
        }));
        typed(&mut ed, &path.display().to_string());
        enter(&mut ed);
        let svg = std::fs::read_to_string(&path).expect("exported");
        std::fs::remove_file(&path).expect("cleanup");
        assert!(svg.starts_with("<?xml"));
    }
}
