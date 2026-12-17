// SPDX-License-Identifier: GPL-3.0-only
//! The grid: its spacing and divisions, drawing it, and setting it.

use wimp::canvas::{Canvas, Rect};

use super::prompt::Ask;
use super::{Action, Editor};
use crate::drawfile::Point;
use crate::units::{self, Unit};

const GRID_DOT: u32 = 0x0044_66AA;
const DIVISION_DOT: u32 = 0x0099_AACC;
/// Closest grid points are drawn, in logical pixels.
const MIN_GAP: f64 = 8.0;
/// Closest division points are drawn.
const MIN_DIVISION_GAP: f64 = 5.0;

impl Editor {
    /// Grid spacing in draw units.
    pub(super) fn grid_step(&self) -> f64 {
        let unit = if self.options.grid_cm {
            Unit::Cm
        } else {
            Unit::In
        };
        (self.options.grid_spacing * unit.draw_units()).max(1.0)
    }

    /// The step points snap to when the grid is locked: the spacing over
    /// the divisions.
    pub(super) fn grid_snap(&self) -> f64 {
        self.grid_step() / f64::from(self.options.grid_divisions.max(1))
    }

    /// The spacing as typed, e.g. `2.54mm` or `0.1in`.
    pub(super) fn grid_spacing_text(&self) -> String {
        units::grid_text(self.options.grid_spacing, self.options.grid_cm)
    }

    /// Sets the spacing from a typed length; Draw keeps it in
    /// centimetres or inches.
    pub(super) fn set_grid_spacing(&mut self, text: &str) -> Action {
        let Some((value, unit)) = units::parse_length(text, self.units) else {
            return self.say(format!("Not a length: {text}"));
        };
        let (spacing, cm) = units::grid_spacing(value, unit);
        self.options.grid_spacing = spacing;
        self.options.grid_cm = cm;
        self.say(format!("Grid every {}", self.grid_spacing_text()))
    }

    /// Asks for the grid spacing.
    pub(super) fn ask_grid_spacing(&mut self) -> Action {
        let current = self.grid_spacing_text();
        self.ask(Ask::GridSpacing, &current)
    }

    pub(super) fn set_grid_divisions(&mut self, n: i64) -> Action {
        match u32::try_from(n) {
            Ok(n @ 1..=100) => {
                self.options.grid_divisions = n;
                Action::Redraw
            }
            _ => self.say("Grid divisions are 1 to 100"),
        }
    }

    /// Grid points as crosses and division points as dots, each only
    /// while they are far enough apart to see.
    pub(super) fn draw_grid(&self, canvas: &mut Canvas, clip: Rect) {
        let step = self.grid_snap();
        let divisions = self.options.grid_divisions.max(1);
        let gap = self.view.k() * step;
        let major_only = gap < MIN_DIVISION_GAP;
        if gap * f64::from(divisions) < MIN_GAP {
            return;
        }
        let first = self.to_draw(clip.x, clip.bottom());
        let last = self.to_draw(clip.right(), clip.y);
        let index = |v: i32| (f64::from(v) / step).floor() as i64;
        for i in index(first.x)..=index(last.x) + 1 {
            for j in index(first.y)..=index(last.y) + 1 {
                let major = i.rem_euclid(i64::from(divisions)) == 0
                    && j.rem_euclid(i64::from(divisions)) == 0;
                if !major && major_only {
                    continue;
                }
                let p = Point::new(
                    (i as f64 * step).round() as i32,
                    (j as f64 * step).round() as i32,
                );
                let (x, y) = self.to_window(p);
                if major {
                    cross(canvas, x, y, clip);
                } else if clip.contains(x, y) {
                    canvas.put(x, y, DIVISION_DOT);
                }
            }
        }
    }
}

fn cross(canvas: &mut Canvas, x: i32, y: i32, clip: Rect) {
    for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
        if clip.contains(x + dx, y + dy) {
            canvas.put(x + dx, y + dy, GRID_DOT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::{run_str, test_editor};

    #[test]
    fn spacing_in_any_unit() {
        let cases = [
            ("GRIDSPACING \"2.54mm\"", "2.54mm", 4608.0),
            ("GRIDSPACING \"0.1in\"", "0.1in", 4608.0),
            ("GRIDSPACING \"1cm\"", "10mm", 18141.7),
            ("GRIDSPACING \"36pt\"", "0.5in", 23040.0),
            ("GRIDSPACING \"5\"", "5mm", 9070.9),
        ];
        for (command, text, step) in cases {
            let mut ed = test_editor();
            run_str(&mut ed, command);
            assert_eq!(ed.grid_spacing_text(), text, "{command}");
            assert!(
                (ed.grid_step() - step).abs() < 0.1,
                "{command}: {}",
                ed.grid_step()
            );
        }
    }

    #[test]
    fn divisions_divide_the_snap() {
        let mut ed = test_editor();
        run_str(&mut ed, "GRIDSPACING \"0.1in\"");
        run_str(&mut ed, "GRIDDIV 4");
        assert_eq!(ed.grid_snap(), 1152.0);
        run_str(&mut ed, "GRIDDIV 0");
        assert_eq!(ed.options.grid_divisions, 4, "refused");
    }
}
