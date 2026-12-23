// SPDX-License-Identifier: GPL-3.0-only
//! Outline fonts for Draw text. Draw files name fonts like `Homerton.Bold.Oblique`
//! map to a generic family (Homerton sans, Trinity serif, Corpus mono)
//! plus weight and slant, and those to a font file on this system:
//! through `fc-match` where fontconfig exists, else from well-known paths.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

/// A generic font family.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Family {
    Sans,
    Serif,
    Mono,
}

/// What a font name in a Draw file asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Query {
    pub family: Family,
    pub bold: bool,
    pub italic: bool,
}

impl Query {
    /// Reads a font name of a Draw file; unknown families count as sans.
    pub fn from_draw_name(name: &str) -> Query {
        let mut parts = name.split('.');
        let family = match parts.next().unwrap_or_default() {
            "Trinity" | "Times" | "NewHall" => Family::Serif,
            "Corpus" | "Courier" => Family::Mono,
            _ => Family::Sans,
        };
        let rest: Vec<&str> = parts.collect();
        let has = |words: &[&str]| rest.iter().any(|r| words.contains(r));
        Query {
            family,
            bold: has(&["Bold", "Heavy", "Black", "Demi"]),
            italic: has(&["Italic", "Oblique"]),
        }
    }

    /// The fontconfig pattern, e.g. `sans:bold:italic`.
    pub fn pattern(&self) -> String {
        let family = match self.family {
            Family::Sans => "sans",
            Family::Serif => "serif",
            Family::Mono => "monospace",
        };
        let bold = if self.bold { ":bold" } else { "" };
        let italic = if self.italic { ":italic" } else { "" };
        format!("{family}{bold}{italic}")
    }
}

/// The bytes of a font file.
pub struct FontData {
    bytes: Vec<u8>,
}

impl FontData {
    /// Parses the first face of the file.
    pub fn face(&self) -> Option<ttf_parser::Face<'_>> {
        ttf_parser::Face::parse(&self.bytes, 0).ok()
    }
}

type Finder = Box<dyn Fn(&Query) -> Option<PathBuf>>;

/// Font files by the names Draw files use, loaded on first use.
pub struct Fonts {
    find: Finder,
    loaded: RefCell<HashMap<Query, Option<Rc<FontData>>>>,
}

impl Fonts {
    /// Fonts installed on this system.
    pub fn system() -> Fonts {
        Fonts::with_finder(Box::new(|q| fc_match(q).or_else(|| well_known(q))))
    }

    /// No outline fonts: all text uses the system font.
    pub fn none() -> Fonts {
        Fonts::with_finder(Box::new(|_| None))
    }

    /// Fonts found by `find`.
    pub fn with_finder(find: Finder) -> Fonts {
        Fonts {
            find,
            loaded: RefCell::default(),
        }
    }

    /// The font file for a font name of a Draw file, if there is one.
    pub fn get(&self, draw_name: &str) -> Option<Rc<FontData>> {
        let query = Query::from_draw_name(draw_name);
        self.loaded
            .borrow_mut()
            .entry(query)
            .or_insert_with(|| load(&(self.find)(&query)?))
            .clone()
    }
}

fn load(path: &Path) -> Option<Rc<FontData>> {
    match std::fs::read(path) {
        Ok(bytes) => {
            let data = FontData { bytes };
            let usable = data.face().is_some();
            usable.then(|| Rc::new(data))
        }
        Err(e) => {
            eprintln!("rsdraw: {}: {e}", path.display());
            None
        }
    }
}

fn fc_match(q: &Query) -> Option<PathBuf> {
    let out = Command::new("fc-match")
        .args(["-f", "%{file}", &q.pattern()])
        .output()
        .ok()?;
    let path = PathBuf::from(String::from_utf8(out.stdout).ok()?);
    (out.status.success() && path.is_file()).then_some(path)
}

fn well_known(q: &Query) -> Option<PathBuf> {
    well_known_paths(q).into_iter().find(|p| p.is_file())
}

/// Where Windows and macOS keep Arial, Times New Roman and Courier New.
fn well_known_paths(q: &Query) -> Vec<PathBuf> {
    let (win, mac) = match q.family {
        Family::Sans => (["arial", "arialbd", "ariali", "arialbi"], "Arial"),
        Family::Serif => (["times", "timesbd", "timesi", "timesbi"], "Times New Roman"),
        Family::Mono => (["cour", "courbd", "couri", "courbi"], "Courier New"),
    };
    let style = usize::from(q.bold) + 2 * usize::from(q.italic);
    let mac_style = ["", " Bold", " Italic", " Bold Italic"][style];
    vec![
        PathBuf::from(format!(r"C:\Windows\Fonts\{}.ttf", win[style])),
        PathBuf::from(format!(
            "/System/Library/Fonts/Supplemental/{mac}{mac_style}.ttf"
        )),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_font_names_become_queries() {
        let q = |family, bold, italic| Query {
            family,
            bold,
            italic,
        };
        let cases = [
            ("Homerton.Medium", q(Family::Sans, false, false), "sans"),
            (
                "Homerton.Bold.Oblique",
                q(Family::Sans, true, true),
                "sans:bold:italic",
            ),
            (
                "Trinity.Medium.Italic",
                q(Family::Serif, false, true),
                "serif:italic",
            ),
            (
                "Corpus.Bold",
                q(Family::Mono, true, false),
                "monospace:bold",
            ),
            ("Sidney", q(Family::Sans, false, false), "sans"),
        ];
        for (name, want, pattern) in cases {
            let got = Query::from_draw_name(name);
            assert_eq!(got, want, "{name}");
            assert_eq!(got.pattern(), pattern, "{name}");
        }
    }

    #[test]
    fn well_known_paths_follow_style() {
        let q = Query::from_draw_name("Trinity.Bold.Italic");
        let paths = well_known_paths(&q);
        let want = [
            r"C:\Windows\Fonts\timesbi.ttf",
            "/System/Library/Fonts/Supplemental/Times New Roman Bold Italic.ttf",
        ];
        assert_eq!(paths, want.map(PathBuf::from));
    }

    #[test]
    fn lookups_are_cached_and_missing_fonts_are_none() {
        let asked = Rc::new(RefCell::new(0));
        let counter = Rc::clone(&asked);
        let fonts = Fonts::with_finder(Box::new(move |_| {
            *counter.borrow_mut() += 1;
            Some(PathBuf::from("/nonexistent/font.ttf"))
        }));
        assert!(fonts.get("Homerton.Medium").is_none());
        assert!(fonts.get("Homerton.Medium").is_none());
        assert_eq!(*asked.borrow(), 1);
    }
}
