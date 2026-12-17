// SPDX-License-Identifier: GPL-3.0-only
//! The box that asks before closing a modified drawing: Discard closes,
//! Cancel keeps the window, Save saves (through the file picker when the
//! drawing has no name yet) and closes once the drawing is saved.

use wimp::canvas::{Canvas, Rect};
use wimp::dialog::{Dialog, DialogEvent};
use wimp::input::Input;

use super::files::Purpose;
use super::{Action, Editor};

/// The answers of the box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Closing {
    Discard,
    Cancel,
    Save,
}

impl Editor {
    /// Closes the window, asking first if the drawing is modified.
    pub(super) fn request_close(&mut self) -> Action {
        if !self.doc.modified() {
            return Action::Close;
        }
        self.popups.close();
        self.prompt = None;
        self.closing = Some(
            Dialog::new("Drawing modified", "Save the changes before closing?")
                .button("Discard", Closing::Discard)
                .button("Cancel", Closing::Cancel)
                .cancel()
                .button("Save", Closing::Save)
                .default(),
        );
        Action::Redraw
    }

    /// Input while the box is open; `None` when it is not.
    pub(super) fn closing_input(&mut self, input: Input) -> Option<Action> {
        let dialog = self.closing.as_mut()?;
        let bounds = Rect::new(0, 0, self.layout.w, self.layout.h);
        Some(match dialog.handle(input, bounds, &self.config.font) {
            DialogEvent::None => Action::None,
            DialogEvent::Redraw => Action::Redraw,
            DialogEvent::Chosen(answer) => {
                self.closing = None;
                Action::Redraw.and(self.answer_closing(answer))
            }
        })
    }

    fn answer_closing(&mut self, answer: Closing) -> Action {
        match answer {
            Closing::Discard => Action::Close,
            Closing::Cancel => Action::Redraw,
            Closing::Save if self.doc.path.is_none() => self.pick_save_for(Purpose::SaveAndClose),
            Closing::Save => self.save_and_close(),
        }
    }

    /// Saves, and closes when that worked.
    pub(super) fn save_and_close(&mut self) -> Action {
        let saved = self.save();
        if self.doc.modified() {
            saved
        } else {
            Action::Close
        }
    }

    pub(super) fn draw_closing(&self, canvas: &mut Canvas) {
        if let Some(dialog) = &self.closing {
            let bounds = Rect::new(0, 0, self.layout.w, self.layout.h);
            dialog.draw(canvas, bounds, &self.config.font);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, test_editor};
    use super::*;
    use wimp::keymap::{Key, Stroke};

    #[test]
    fn modified_drawings_ask_before_closing() {
        let cases = [
            (Input::Char('d'), Action::Close, false),
            (
                Input::Key(Stroke::plain(Key::Escape)),
                Action::Redraw,
                false,
            ),
            (Input::Char('c'), Action::Redraw, false),
            (Input::Key(Stroke::plain(Key::Return)), Action::Redraw, true),
        ];
        for (answer, want, picking) in cases {
            let mut ed = test_editor();
            ed.doc.edit(|_| {});
            assert_eq!(ed.handle(Input::CloseRequest), Action::Redraw);
            assert!(ed.closing.is_some(), "the box is open");
            assert_eq!(ed.handle(answer), want, "{answer:?}");
            assert!(ed.closing.is_none(), "{answer:?} closes the box");
            assert_eq!(
                ed.picker.is_some(),
                picking,
                "{answer:?}: Save asks for a name"
            );
        }
    }

    #[test]
    fn unmodified_drawings_just_close() {
        assert_eq!(test_editor().handle(Input::CloseRequest), Action::Close);
    }

    #[test]
    fn info_shows_until_ok() {
        let mut ed = test_editor();
        let info = wimp::command::parse("INFO").expect("a command");
        assert_eq!(ed.run(&info), Action::Redraw);
        assert!(ed.info.is_open());
        assert_eq!(
            ed.handle(Input::Key(Stroke::plain(Key::Return))),
            Action::Redraw
        );
        assert!(!ed.info.is_open());
    }
}
