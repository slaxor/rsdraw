// SPDX-License-Identifier: GPL-3.0-only
//! Line, fill and text style: the defaults for new objects, and changes
//! applied to selected ones.

use crate::drawfile::{
    Bbox, Cap, Colour, Dash, Drawing, Element, FontTable, Join, Object, Path, Point, Text,
};
use crate::edit;

/// Draw units per point.
pub const POINT: u32 = 640;

/// The named line patterns: dash and gap lengths in points.
pub const PATTERNS: [&[u32]; 4] = [&[], &[6, 3], &[1, 2], &[6, 2, 1, 2]];

/// How new objects look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Style {
    pub fill: Colour,
    pub line: Colour,
    /// Line width in draw units, 0 is thin.
    pub width: u32,
    pub join: Join,
    pub start_cap: Cap,
    pub end_cap: Cap,
    pub even_odd: bool,
    /// Index into [`PATTERNS`].
    pub pattern: usize,
    pub font: String,
    /// Font size in draw units.
    pub font_size: u32,
    pub text_colour: Colour,
}

impl Default for Style {
    fn default() -> Self {
        Style {
            fill: Colour::NONE,
            line: Colour::BLACK,
            width: 0,
            join: Join::Mitred,
            start_cap: Cap::Butt,
            end_cap: Cap::Butt,
            even_odd: false,
            pattern: 0,
            font: "Homerton.Medium".into(),
            font_size: 12 * POINT,
            text_colour: Colour::BLACK,
        }
    }
}

/// One style setting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Fill(Colour),
    Line(Colour),
    Width(u32),
    Join(Join),
    StartCap(Cap),
    EndCap(Cap),
    EvenOdd(bool),
    Pattern(usize),
    Font(String),
    FontSize(u32),
    TextColour(Colour),
}

impl Style {
    /// Takes over `change` for new objects.
    pub fn apply(&mut self, change: &Change) {
        match change.clone() {
            Change::Fill(c) => self.fill = c,
            Change::Line(c) => self.line = c,
            Change::Width(w) => self.width = w,
            Change::Join(j) => self.join = j,
            Change::StartCap(c) => self.start_cap = c,
            Change::EndCap(c) => self.end_cap = c,
            Change::EvenOdd(e) => self.even_odd = e,
            Change::Pattern(p) => self.pattern = p.min(PATTERNS.len() - 1),
            Change::Font(f) => self.font = f,
            Change::FontSize(s) => self.font_size = s,
            Change::TextColour(c) => self.text_colour = c,
        }
    }

    /// Whether `change` describes the current style, for menu ticks.
    pub fn has(&self, change: &Change) -> bool {
        let mut changed = self.clone();
        changed.apply(change);
        changed == *self
    }

    /// A new path in this style.
    pub fn path(&self, elements: Vec<Element>) -> Path {
        let mut p = Path {
            high: 0,
            bbox: Bbox::default(),
            fill: self.fill,
            outline: self.line,
            width: self.width,
            style: Path::style_word(self.join, self.start_cap, self.end_cap, self.even_odd),
            dash: dash(self.pattern),
            elements,
        };
        p.bbox = edit::path_bbox(&p);
        p
    }

    /// A new text object in this style using font `number`; its box is
    /// left to [`edit::rebox`].
    pub fn text(&self, text: Vec<u8>, origin: Point, number: u8) -> Text {
        Text {
            high: 0,
            bbox: Bbox::new(origin.x, origin.y, origin.x, origin.y),
            transform: None,
            font_flags: 0,
            colour: self.text_colour,
            background: Colour::WHITE,
            style: u32::from(number),
            size: (self.font_size, self.font_size),
            origin,
            text,
        }
    }
}

fn dash(pattern: usize) -> Option<Dash> {
    let lengths = PATTERNS.get(pattern).filter(|p| !p.is_empty())?;
    Some(Dash {
        offset: 0,
        pattern: lengths.iter().map(|l| l * POINT).collect(),
    })
}

/// Applies `change` to an object: path settings to paths, text settings
/// to text, both to the members of groups. Text fonts must already be in
/// the font table as `font`.
pub fn change_object(object: &mut Object, change: &Change, font: u8) {
    match object {
        Object::Path(p) => change_path(p, change),
        Object::Text(t) => match *change {
            Change::TextColour(c) => t.colour = c,
            Change::FontSize(s) => t.size = (s, s),
            Change::Font(_) => t.style = t.style & !0xFF | u32::from(font),
            _ => {}
        },
        Object::Group(g) => g
            .objects
            .iter_mut()
            .for_each(|o| change_object(o, change, font)),
        Object::Tagged(t) => change_object(&mut t.object, change, font),
        Object::FontTable(_) | Object::Opaque(_) => {}
    }
}

fn change_path(p: &mut Path, change: &Change) {
    let (join, start, end, even_odd) = (p.join(), p.start_cap(), p.end_cap(), p.even_odd());
    let restyle = |p: &mut Path, join, start, end, even_odd| {
        let keep = p.style & !0x7F;
        p.style = keep | Path::style_word(join, start, end, even_odd) & 0x7F;
    };
    match *change {
        Change::Fill(c) => p.fill = c,
        Change::Line(c) => p.outline = c,
        Change::Width(w) => {
            p.width = w;
            p.bbox = edit::path_bbox(p);
        }
        Change::Join(j) => restyle(p, j, start, end, even_odd),
        Change::StartCap(c) => restyle(p, join, c, end, even_odd),
        Change::EndCap(c) => restyle(p, join, start, c, even_odd),
        Change::EvenOdd(e) => restyle(p, join, start, end, e),
        Change::Pattern(n) => p.dash = dash(n),
        Change::Font(_) | Change::FontSize(_) | Change::TextColour(_) => {}
    }
}

/// The number of font `name` in the drawing's font table, adding the
/// font (and the table, at the front) when missing.
pub fn font_number(drawing: &mut Drawing, name: &str) -> u8 {
    let table_at = drawing
        .objects
        .iter()
        .position(|o| matches!(o, Object::FontTable(_)));
    let at = table_at.unwrap_or_else(|| {
        drawing
            .objects
            .insert(0, Object::FontTable(FontTable::default()));
        0
    });
    let Object::FontTable(table) = &mut drawing.objects[at] else {
        unreachable!("index of the font table")
    };
    table.number(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_paths_carry_the_style() {
        let style = Style {
            width: POINT,
            end_cap: Cap::Triangle,
            pattern: 1,
            ..Style::default()
        };
        let p = style.path(edit::polyline(
            &[Point::new(0, 0), Point::new(1000, 0)],
            false,
        ));
        assert_eq!(
            (p.end_cap(), p.width, p.bbox),
            (Cap::Triangle, 640, Bbox::new(-320, -320, 1320, 320))
        );
        assert_eq!(p.dash.map(|d| d.pattern), Some(vec![3840, 1920]));
    }

    #[test]
    fn changes_reach_the_right_objects() {
        let style = Style::default();
        let path = Object::Path(style.path(edit::rectangle(Point::new(0, 0), Point::new(10, 10))));
        let text = Object::Text(style.text(b"hi".to_vec(), Point::new(0, 0), 1));
        let cases = [
            (Change::Fill(Colour::WHITE), true, false),
            (Change::Join(Join::Round), true, false),
            (Change::Pattern(2), true, false),
            (Change::TextColour(Colour::WHITE), false, true),
            (Change::Font("Trinity.Medium".into()), false, true),
        ];
        for (change, path_changes, text_changes) in cases {
            let (mut p, mut t) = (path.clone(), text.clone());
            change_object(&mut p, &change, 2);
            change_object(&mut t, &change, 2);
            assert_eq!(
                (p != path, t != text),
                (path_changes, text_changes),
                "{change:?}"
            );
        }
    }

    #[test]
    fn style_word_changes_keep_triangle_size() {
        let mut p = Style::default().path(Vec::new());
        p.style |= 0x2030_0000;
        change_path(&mut p, &Change::Join(Join::Bevelled));
        assert_eq!((p.join(), p.style >> 16), (Join::Bevelled, 0x2030 | 0x1010));
    }

    #[test]
    fn ticks_follow_the_style() {
        let style = Style::default();
        let cases = [
            (Change::Width(0), true),
            (Change::Width(640), false),
            (Change::Fill(Colour::NONE), true),
            (Change::Font("Homerton.Medium".into()), true),
        ];
        for (change, want) in cases {
            assert_eq!(style.has(&change), want, "{change:?}");
        }
    }

    #[test]
    fn fonts_are_added_once() {
        let mut d = Drawing::default();
        let cases = [
            ("Homerton.Medium", 1),
            ("Trinity.Medium", 2),
            ("Homerton.Medium", 1),
        ];
        for (name, want) in cases {
            assert_eq!(font_number(&mut d, name), want, "{name}");
        }
        assert_eq!(d.fonts().map(|t| t.0.len()), Some(2));
    }
}
