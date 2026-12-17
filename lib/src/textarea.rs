// SPDX-License-Identifier: GPL-3.0-only
//! Text areas (object type 9): text with `\` escape sequences flowed
//! into columns. This handles the common escapes; underlining, vertical
//! moves and background colours are read and ignored.
//!
//! The object holds column objects (type 10, a box each), a zero word,
//! two reserved words, foreground and background colours, then the text.

use std::collections::HashMap;

use crate::drawfile::{Bbox, Colour, FontTable, Point, Text};
use crate::render::Typeface;
use crate::text;

const POINT: i32 = 640;
const COLUMN: u32 = 10;

/// A text area laid out as plain text objects.
pub struct Laid {
    pub table: FontTable,
    pub lines: Vec<Text>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Align {
    Left,
    Right,
    Centre,
}

/// One piece of the text: a word, or a change of layout.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Word(Vec<u8>),
    Break,
    Paragraph,
    Font(u8),
    Define {
        number: u8,
        name: String,
        size: (i32, i32),
    },
    Colour(Colour),
    Align(Align),
    Leading(i32),
    ParagraphGap(i32),
    Margins(i32, i32),
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    let b = data.get(at..at + 4)?;
    Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// The column boxes and where the colours and text start.
fn columns(data: &[u8]) -> (Vec<Bbox>, usize) {
    let mut boxes = Vec::new();
    let mut at = 0;
    while word(data, at) == Some(COLUMN) {
        let i = |n: usize| word(data, at + 8 + 4 * n).unwrap_or(0) as i32;
        boxes.push(Bbox::new(i(0), i(1), i(2), i(3)));
        at += 24;
    }
    (boxes, at + 4 + 8)
}

/// Splits text area source into tokens.
fn tokens(src: &[u8]) -> Vec<Token> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut word = Vec::new();
    let flush = |word: &mut Vec<u8>, out: &mut Vec<Token>| {
        if !word.is_empty() {
            out.push(Token::Word(std::mem::take(word)));
        }
    };
    while i < src.len() {
        match src[i] {
            b'\\' => {
                let (token, next) = escape(src, i + 1);
                match token {
                    Some(Token::Word(w)) => word.extend(w),
                    Some(t) => {
                        flush(&mut word, &mut out);
                        out.push(t);
                    }
                    None => {}
                }
                i = next;
            }
            b'\n' => {
                flush(&mut word, &mut out);
                let blank = src.get(i + 1) == Some(&b'\n');
                if blank {
                    out.push(Token::Paragraph);
                    while src.get(i + 1) == Some(&b'\n') {
                        i += 1;
                    }
                }
                i += 1;
            }
            b' ' | b'\t' => {
                flush(&mut word, &mut out);
                i += 1;
            }
            c => {
                word.push(c);
                i += 1;
            }
        }
    }
    flush(&mut word, &mut out);
    out
}

/// Reads the arguments of an escape up to `/` or a newline.
fn args(src: &[u8], at: usize) -> (Vec<String>, usize) {
    let end = src[at..]
        .iter()
        .position(|&c| c == b'/' || c == b'\n')
        .map_or(src.len(), |n| at + n);
    let text: String = src[at..end].iter().map(|&b| char::from(b)).collect();
    let next = (end + 1).min(src.len());
    (text.split_whitespace().map(String::from).collect(), next)
}

fn escape(src: &[u8], at: usize) -> (Option<Token>, usize) {
    let Some(&c) = src.get(at) else {
        return (None, at);
    };
    let points = |s: &String| s.parse::<f64>().map(|p| (p * f64::from(POINT)) as i32).ok();
    match c {
        b'\\' => (Some(Token::Word(b"\\".to_vec())), at + 1),
        b'-' => (None, at + 1),
        b'\n' => (Some(Token::Break), at + 1),
        b';' => {
            let end = src[at..]
                .iter()
                .position(|&c| c == b'\n')
                .map_or(src.len(), |n| at + n + 1);
            (None, end)
        }
        b'0'..=b'9' => {
            let end = src[at..]
                .iter()
                .position(|c| !c.is_ascii_digit())
                .map_or(src.len(), |n| at + n);
            let number = std::str::from_utf8(&src[at..end])
                .ok()
                .and_then(|s| s.parse().ok());
            let next = if src.get(end) == Some(&b'/') {
                end + 1
            } else {
                end
            };
            (number.map(Token::Font), next)
        }
        b'A' => {
            let align = match src.get(at + 1) {
                Some(b'R') => Align::Right,
                Some(b'C') => Align::Centre,
                _ => Align::Left,
            };
            let next = if src.get(at + 2) == Some(&b'/') {
                at + 3
            } else {
                at + 2
            };
            (Some(Token::Align(align)), next)
        }
        _ => {
            let (a, next) = args(src, at + 1);
            let token = match (c, a.as_slice()) {
                (b'F', [n, name, size, rest @ ..]) => {
                    n.parse()
                        .ok()
                        .zip(points(size))
                        .map(|(number, h)| Token::Define {
                            number,
                            name: name.clone(),
                            size: (rest.first().and_then(points).unwrap_or(h), h),
                        })
                }
                (b'C', [r, g, b]) => {
                    let c = |s: &String| s.parse::<u8>().ok();
                    Some(Token::Colour(Colour::rgb(
                        c(r).unwrap_or(0),
                        c(g).unwrap_or(0),
                        c(b).unwrap_or(0),
                    )))
                }
                (b'L', [l]) => points(l).map(Token::Leading),
                (b'P', [p]) => points(p).map(Token::ParagraphGap),
                (b'M', [l, r]) => points(l).zip(points(r)).map(|(l, r)| Token::Margins(l, r)),
                _ => None,
            };
            (token, next)
        }
    }
}

/// The current look of words.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Look {
    font: u8,
    size: (i32, i32),
    colour: Colour,
}

struct Flow<'a> {
    typeface: &'a Typeface<'a>,
    table: FontTable,
    sizes: HashMap<u8, (i32, i32)>,
    columns: Vec<Bbox>,
    column: usize,
    y: i32,
    leading: i32,
    margins: (i32, i32),
    align: Align,
    line: Vec<(Look, Vec<u8>)>,
    lines: Vec<Text>,
}

impl Flow<'_> {
    fn text(&self, look: Look, text: Vec<u8>, origin: Point) -> Text {
        Text {
            high: 0,
            bbox: Bbox::default(),
            transform: None,
            font_flags: 0,
            colour: look.colour,
            background: Colour::WHITE,
            style: u32::from(look.font),
            size: (look.size.0.max(1) as u32, look.size.1.max(1) as u32),
            origin,
            text,
        }
    }

    fn width(&self, look: Look, text: &[u8]) -> i32 {
        let t = self.text(look, text.to_vec(), Point::default());
        text::shape(
            &t,
            self.typeface.fonts,
            Some(&self.table),
            self.typeface.system,
        )
        .advance
    }

    fn room(&self) -> i32 {
        self.columns
            .get(self.column)
            .map_or(0, |c| c.x1 - c.x0 - self.margins.0 - self.margins.1)
    }

    /// The line as runs of words in one look, with spaces between.
    fn runs(&self) -> Vec<(Look, Vec<u8>)> {
        let mut runs: Vec<(Look, Vec<u8>)> = Vec::new();
        for (look, w) in &self.line {
            match runs.last_mut() {
                Some((l, text)) if l == look => {
                    text.push(b' ');
                    text.extend_from_slice(w);
                }
                Some((_, text)) => {
                    text.push(b' ');
                    runs.push((*look, w.clone()));
                }
                None => runs.push((*look, w.clone())),
            }
        }
        runs
    }

    fn line_width(&self) -> i32 {
        self.runs()
            .iter()
            .map(|(look, t)| self.width(*look, t))
            .sum()
    }

    fn add(&mut self, look: Look, w: Vec<u8>) {
        self.line.push((look, w));
        if self.line.len() > 1 && self.line_width() > self.room() {
            let last = self.line.pop().expect("just pushed");
            self.flush();
            self.line.push(last);
        }
    }

    fn flush(&mut self) {
        let Some(column) = self.columns.get(self.column).copied() else {
            self.line.clear();
            return;
        };
        if self.y < column.y0 {
            self.column += 1;
            self.y = self
                .columns
                .get(self.column)
                .map_or(0, |c| c.y1 - self.leading);
            return self.flush();
        }
        let width = self.line_width();
        let free = self.room() - width;
        let mut x = column.x0
            + self.margins.0
            + match self.align {
                Align::Left => 0,
                Align::Right => free,
                Align::Centre => free / 2,
            };
        for (look, text) in self.runs() {
            let advance = self.width(look, &text);
            let t = self.text(look, text, Point::new(x, self.y));
            self.lines.push(t);
            x += advance;
        }
        self.line.clear();
        self.y -= self.leading;
    }
}

/// Lays out a text area's data.
pub fn layout(data: &[u8], typeface: &Typeface) -> Laid {
    let (columns, colours_at) = columns(data);
    let foreground = word(data, colours_at).map_or(Colour::BLACK, Colour);
    let src = data.get(colours_at + 8..).unwrap_or_default();
    let src = &src[..src.iter().position(|&b| b == 0).unwrap_or(src.len())];
    let leading = 10 * POINT;
    let mut flow = Flow {
        typeface,
        table: FontTable::default(),
        sizes: HashMap::new(),
        y: columns.first().map_or(0, |c| c.y1 - leading),
        columns,
        column: 0,
        leading,
        margins: (POINT, POINT),
        align: Align::Left,
        line: Vec::new(),
        lines: Vec::new(),
    };
    let mut look = Look {
        font: 0,
        size: (10 * POINT, 10 * POINT),
        colour: foreground,
    };
    let mut gap = 10 * POINT;
    for token in tokens(src) {
        match token {
            Token::Word(w) => flow.add(look, w),
            Token::Break => flow.flush(),
            Token::Paragraph => {
                flow.flush();
                flow.y -= gap;
            }
            Token::Define { number, name, size } => {
                flow.table.0.push((number, name));
                flow.sizes.insert(number, size);
            }
            Token::Font(n) => {
                look.font = n;
                look.size = flow.sizes.get(&n).copied().unwrap_or(look.size);
            }
            Token::Colour(c) => look.colour = c,
            Token::Align(a) => flow.align = a,
            Token::Leading(l) => flow.leading = l,
            Token::ParagraphGap(p) => gap = p,
            Token::Margins(l, r) => flow.margins = (l, r),
        }
    }
    flow.flush();
    Laid {
        table: flow.table,
        lines: flow.lines,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::fonts::Fonts;
    use wimp::font::Font;

    /// Text area data: one column per box, then `text`.
    pub(crate) fn area(boxes: &[Bbox], text: &str) -> Vec<u8> {
        let mut d = Vec::new();
        let mut put = |v: i32| d.extend_from_slice(&v.to_le_bytes());
        for b in boxes {
            for v in [10, 24, b.x0, b.y0, b.x1, b.y1] {
                put(v);
            }
        }
        for v in [0, 0, 0, Colour::BLACK.0 as i32, Colour::WHITE.0 as i32] {
            put(v);
        }
        d.extend_from_slice(text.as_bytes());
        d.push(0);
        while d.len() % 4 != 0 {
            d.push(0);
        }
        d
    }

    #[test]
    fn escapes_become_tokens() {
        let src = b"\\! 1\n\\F 1 Trinity.Medium 12\n\\1 Hello \\C 255 0 0/red\\\\x\n\\AC\nnext\n\nNew para\\\nbreak";
        let want = vec![
            Token::Define {
                number: 1,
                name: "Trinity.Medium".into(),
                size: (12 * POINT, 12 * POINT),
            },
            Token::Font(1),
            Token::Word(b"Hello".to_vec()),
            Token::Colour(Colour::rgb(255, 0, 0)),
            Token::Word(b"red\\x".to_vec()),
            Token::Align(Align::Centre),
            Token::Word(b"next".to_vec()),
            Token::Paragraph,
            Token::Word(b"New".to_vec()),
            Token::Word(b"para".to_vec()),
            Token::Break,
            Token::Word(b"break".to_vec()),
        ];
        assert_eq!(tokens(src), want);
    }

    #[test]
    fn words_wrap_within_the_column() {
        let font = Font::spleen();
        let typeface = Typeface {
            fonts: &Fonts::none(),
            system: font.base(),
            pictures: &Default::default(),
        };
        let column = Bbox::new(0, 0, 100 * POINT, 100 * POINT);
        let text = "\\! 1\n\\F 0 System 10\n\\0 aaaa bbbb cccc dddd";
        let laid = layout(&area(&[column], text), &typeface);
        let lines: Vec<(String, i32)> = laid
            .lines
            .iter()
            .map(|t| (t.string(), t.origin.y))
            .collect();
        assert_eq!(
            lines,
            [
                ("aaaa bbbb".into(), 90 * POINT),
                ("cccc dddd".into(), 80 * POINT)
            ]
        );
        assert_eq!(laid.lines[0].origin.x, POINT, "left margin");
    }

    #[test]
    fn overflow_moves_to_the_next_column() {
        let font = Font::spleen();
        let typeface = Typeface {
            fonts: &Fonts::none(),
            system: font.base(),
            pictures: &Default::default(),
        };
        let short = |x: i32| Bbox::new(x, 75 * POINT, x + 100 * POINT, 100 * POINT);
        let text = "\\! 1\n\\F 0 System 10\n\\0 aaaa bbbb cccc dddd eeee ffff";
        let laid = layout(&area(&[short(0), short(200 * POINT)], text), &typeface);
        let starts: Vec<i32> = laid.lines.iter().map(|t| t.origin.x).collect();
        assert_eq!(starts, [POINT, POINT, 201 * POINT]);
    }
}
