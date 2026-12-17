// SPDX-License-Identifier: GPL-3.0-only
//! Defaults kept between runs, in a small text file: one `name value`
//! per line, `|` starts a comment. Drawings without settings of their own
//! use them; new drawings start with their paper and grid.
//!
//! ```text
//! units mm
//! rulers on
//! library on
//! paper A4
//! landscape off
//! grid 10mm
//! divisions 2
//! gridshow off
//! gridlock off
//! print lp -o print-scaling=none
//! ```

use std::io;
use std::path::PathBuf;

use crate::drawfile::Options;
use crate::units::{self, Unit};

/// Paper names, A0 to A5.
const PAPERS: [&str; 6] = ["A0", "A1", "A2", "A3", "A4", "A5"];

/// What windows start with, and the file it is kept in.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub path: Option<PathBuf>,
    /// Units of rulers and measurements.
    pub units: Unit,
    pub rulers: bool,
    /// The library pane beside the drawing.
    pub library: bool,
    /// Paper and grid of new drawings; zoom and the rest are Draw's
    /// defaults.
    pub options: Options,
    /// The command PRINT runs, the PDF file's name added at the end.
    pub print: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            path: None,
            units: Unit::default(),
            rulers: true,
            library: true,
            options: Options::default(),
            print: "lp -o print-scaling=none".into(),
        }
    }
}

impl Settings {
    /// Settings from `text`; lines it cannot use are reported and
    /// skipped.
    pub fn parse(text: &str) -> (Settings, Vec<String>) {
        let mut s = Settings::default();
        let mut problems = Vec::new();
        for (n, line) in text.lines().enumerate() {
            let line = line.split('|').next().unwrap_or_default().trim();
            if line.is_empty() {
                continue;
            }
            let (name, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if !s.set(name, value.trim()) {
                problems.push(format!("line {}: {line}", n + 1));
            }
        }
        (s, problems)
    }

    fn set(&mut self, name: &str, value: &str) -> bool {
        let on = match value {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        let o = &mut self.options;
        match (name, on) {
            ("units", _) => match Unit::parse(value) {
                Some(u) => self.units = u,
                None => return false,
            },
            ("rulers", Some(on)) => self.rulers = on,
            ("library", Some(on)) => self.library = on,
            ("landscape", Some(on)) => o.landscape = on,
            ("gridshow", Some(on)) => o.grid_shown = on,
            ("gridlock", Some(on)) => o.grid_locked = on,
            ("paper", _) => match PAPERS.iter().position(|p| p.eq_ignore_ascii_case(value)) {
                Some(n) => o.paper = n as u8,
                None => return false,
            },
            ("grid", _) => match units::parse_length(value, Unit::Mm) {
                Some((v, unit)) => (o.grid_spacing, o.grid_cm) = units::grid_spacing(v, unit),
                None => return false,
            },
            ("print", _) => self.print = value.into(),
            ("divisions", _) => match value.parse() {
                Ok(n @ 1..=100) => o.grid_divisions = n,
                _ => return false,
            },
            _ => return false,
        }
        true
    }

    /// The settings as their file holds them.
    pub fn to_text(&self) -> String {
        let on = |b: bool| if b { "on" } else { "off" };
        let o = &self.options;
        let lines = [
            ("units", self.units.name().to_owned()),
            ("rulers", on(self.rulers).into()),
            ("library", on(self.library).into()),
            ("paper", PAPERS[usize::from(o.paper.min(5))].into()),
            ("landscape", on(o.landscape).into()),
            ("grid", units::grid_text(o.grid_spacing, o.grid_cm)),
            ("divisions", o.grid_divisions.to_string()),
            ("gridshow", on(o.grid_shown).into()),
            ("gridlock", on(o.grid_locked).into()),
            ("print", self.print.clone()),
        ];
        let mut text = String::from("| drawplus defaults, written by drawplus\n");
        for (name, value) in lines {
            text.push_str(&format!("{name} {value}\n"));
        }
        text
    }

    /// Writes the settings to their file, if they have one, making the
    /// directory if needed.
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            wimp::store::create_dir_all(dir)?;
        }
        wimp::store::write(path, self.to_text())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let cases = [
            ("", Settings::default(), 0),
            (
                "units in\nrulers off | no rulers\nlibrary off\n",
                Settings {
                    units: Unit::In,
                    rulers: false,
                    library: false,
                    ..Settings::default()
                },
                0,
            ),
            (
                "units furlong\nzoom 2\nrulers maybe",
                Settings::default(),
                3,
            ),
            ("paper B5\ngrid wide\ndivisions 0", Settings::default(), 3),
            (
                "grid 0.1in\ndivisions 4\ngridlock on",
                Settings {
                    options: Options {
                        grid_spacing: 0.1,
                        grid_cm: false,
                        grid_divisions: 4,
                        grid_locked: true,
                        ..Options::default()
                    },
                    ..Settings::default()
                },
                0,
            ),
        ];
        for (text, want, problems) in cases {
            let (got, found) = Settings::parse(text);
            assert_eq!((got, found.len()), (want, problems), "{text:?}");
        }
    }

    #[test]
    fn written_settings_read_back() {
        let s = Settings {
            units: Unit::Pt,
            library: false,
            options: Options {
                paper: 3,
                landscape: true,
                grid_spacing: 0.1,
                grid_cm: false,
                grid_divisions: 4,
                grid_shown: true,
                grid_locked: true,
                ..Options::default()
            },
            ..Settings::default()
        };
        assert_eq!(Settings::parse(&s.to_text()), (s, Vec::new()));
    }
}
