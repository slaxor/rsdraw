// SPDX-License-Identifier: GPL-3.0-only
//! The status line as a prompt: angles, names, grid settings, typed into
//! a text field after the question.

use wimp::canvas::Rect;
use wimp::field::TextField;
use wimp::keymap::{Key, Stroke};

use super::{Action, Editor};

/// What the prompt asks for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Ask {
    Rotate,
    LayerName(u8),
    /// The name to store the selection under in the library.
    LibraryAdd,
    /// A new name for this library object.
    LibraryRename(String),
    GridSpacing,
    GridDivisions,
}

/// A question in the status line and the answer typed so far.
pub(super) struct Prompt {
    ask: Ask,
    pub(super) text: TextField,
}

impl Prompt {
    pub(super) fn label(&self) -> String {
        match &self.ask {
            Ask::Rotate => "Rotate by degrees (anticlockwise): ".into(),
            Ask::LayerName(n) => format!("Name of layer {n}: "),
            Ask::LibraryAdd => "Add to library as: ".into(),
            Ask::LibraryRename(from) => format!("Rename {from} to: "),
            Ask::GridSpacing => "Grid spacing (e.g. 2.54mm, 0.1in): ".into(),
            Ask::GridDivisions => "Grid divisions: ".into(),
        }
    }
}

impl Editor {
    pub(super) fn ask(&mut self, ask: Ask, initial: &str) -> Action {
        self.popups.close();
        self.prompt = Some(Prompt {
            ask,
            text: TextField::new(initial),
        });
        Action::Redraw
    }

    pub(super) fn prompt_char(&mut self, c: char) -> Action {
        let Some(prompt) = &mut self.prompt else {
            return Action::None;
        };
        prompt.text.insert(c);
        Action::Redraw
    }

    pub(super) fn prompt_key(&mut self, stroke: Stroke) -> Action {
        let Some(prompt) = &mut self.prompt else {
            return Action::None;
        };
        match stroke.key {
            Key::Escape => self.prompt = None,
            Key::Return => {
                let Prompt { ask, text } = self.prompt.take().expect("checked above");
                return self.answer(ask, text.text());
            }
            _ if prompt.text.key(stroke) => {}
            _ => return Action::None,
        }
        Action::Redraw
    }

    /// Where the prompt's text field is in the status line, when there
    /// is a prompt.
    pub(super) fn prompt_field(&self) -> Option<Rect> {
        let prompt = self.prompt.as_ref()?;
        let r = self.status_rect();
        let x = r.x + 4 + self.config.font.str_width(&prompt.label());
        Some(Rect::new(x, r.y + 1, (r.right() - x - 4).max(0), r.h - 1))
    }

    pub(super) fn prompt_click(&mut self, x: i32, field: Rect) -> Action {
        let font = &self.config.font;
        if let Some(prompt) = &mut self.prompt {
            prompt.text.click(x, field, font);
        }
        Action::Redraw
    }

    fn answer(&mut self, ask: Ask, text: &str) -> Action {
        match ask {
            _ if text.trim().is_empty() => Action::Redraw,
            Ask::LayerName(n) => {
                self.layers.get_mut(n).name = Some(text.trim().into());
                Action::Redraw
            }
            Ask::LibraryAdd => self.library_store(text.trim()),
            Ask::LibraryRename(from) => self.library_rename(&from, text.trim()),
            Ask::GridSpacing => self.set_grid_spacing(text),
            Ask::GridDivisions => match text.trim().parse() {
                Ok(n) => self.set_grid_divisions(n),
                Err(_) => self.say(format!("Not a number: {text}")),
            },
            Ask::Rotate => match (text.trim().parse::<f64>(), self.selection_box()) {
                (Ok(degrees), Some(b)) => {
                    self.rotate_selection(super::commands::centre(b), degrees)
                }
                (Err(_), _) => self.say(format!("Not an angle: {text}")),
                (_, None) => self.say("Nothing selected"),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Input, test_editor};
    use super::*;

    #[test]
    fn answers_are_edited_in_the_middle() {
        let mut ed = test_editor();
        ed.ask(Ask::LayerName(1), "Pats");
        for key in [Key::Left, Key::Backspace] {
            ed.handle(Input::Key(Stroke::plain(key)));
        }
        ed.handle(Input::Char('d'));
        assert_eq!(ed.prompt.as_ref().map(|p| p.text.text()), Some("Pads"));
        ed.handle(Input::Key(Stroke::plain(Key::Return)));
        assert_eq!(ed.layers.get(1).name.as_deref(), Some("Pads"));
    }

    #[test]
    fn clicks_in_the_field_move_the_caret_and_elsewhere_cancel() {
        let mut ed = test_editor();
        ed.ask(Ask::LayerName(1), "Pads");
        let field = ed.prompt_field().expect("a prompt");
        let press = |x: i32, y: i32| Input::Press {
            x,
            y,
            button: wimp::input::Button::Select,
        };
        ed.handle(press(field.x + 2, field.y + field.h / 2));
        ed.handle(Input::Key(Stroke::plain(Key::Delete)));
        assert_eq!(ed.prompt.as_ref().map(|p| p.text.text()), Some("ads"));
        ed.handle(press(200, 200));
        assert!(ed.prompt.is_none());
    }
}
