// SPDX-License-Identifier: GPL-3.0-only
//! Rulers along the top and left of the drawing area, and measurements
//! in the status line, both in the chosen units.

use wimp::canvas::{Canvas, Rect};
use wimp::palette::{BLACK, GREY1, GREY4, RED};

use super::tools::{Drag, Pending};
use super::{Action, Editor};
use crate::drawfile::{Bbox, Options, Point};
use crate::settings::Settings;
use crate::units::Unit;

/// Labels at least this far apart, in logical pixels.
const LABEL_GAP: f64 = 60.0;
/// Small ticks at least this far apart.
const TICK_GAP: f64 = 4.0;
/// Characters a label on the vertical ruler may have.
const LEFT_CHARS: i32 = 4;

impl Editor {
    /// Widths of the vertical ruler and heights of the horizontal one,
    /// 0 when the rulers are hidden.
    pub(super) fn ruler_sizes(&self) -> (i32, i32) {
        if !self.rulers {
            return (0, 0);
        }
        let font = &self.config.font;
        (font.width * LEFT_CHARS + 6, font.height + 6)
    }

    pub(super) fn set_units(&mut self, name: &str) -> Action {
        match Unit::parse(name) {
            Some(unit) => {
                self.units = unit;
                self.doc_settings.units = Some(unit);
                Action::Redraw
            }
            None => self.say("UNITS needs \"mm\", \"cm\", \"in\" or \"pt\""),
        }
    }

    /// Makes this window's settings the defaults: for drawings without
    /// their own, and for the paper and grid of new drawings.
    pub(super) fn make_default(&mut self) -> Action {
        let kept = self.config.settings.borrow().clone();
        let defaults = Settings {
            path: kept.path,
            print: kept.print,
            units: self.units,
            rulers: self.rulers,
            library: self.library_pane,
            options: Options {
                zoom: (1, 1),
                ..self.options
            },
        };
        let saved = defaults.save();
        self.config.settings.replace(defaults);
        match saved {
            Ok(()) => self.say("These are now the defaults"),
            Err(e) => self.say(format!("Defaults not saved: {e}")),
        }
    }

    pub(super) fn draw_rulers(&self, canvas: &mut Canvas) {
        let (left, top) = self.ruler_sizes();
        if left == 0 {
            return;
        }
        let d = self.drawing_rect();
        let across = Rect::new(d.x, d.y - top, d.w, top);
        let down = Rect::new(d.x - left, d.y, left, d.h);
        let corner = Rect::new(d.x - left, d.y - top, left, top);
        for r in [across, down, corner] {
            canvas.fill(r, GREY1);
        }
        canvas.fill(
            Rect::new(corner.x, corner.bottom() - 1, d.right() - corner.x, 1),
            GREY4,
        );
        canvas.fill(
            Rect::new(corner.right() - 1, corner.y, 1, d.bottom() - corner.y),
            GREY4,
        );
        let font = &self.config.font;
        font.draw_str(canvas, corner.x + 3, corner.y + 3, self.units.name(), BLACK);
        let scale = Scale::new(self.units, self.view.k());
        self.ticks_across(canvas, across, &scale);
        self.ticks_down(canvas, down, &scale);
        if let Some((x, y)) = self.pointer.filter(|&(x, y)| d.contains(x, y)) {
            canvas.fill(Rect::new(x, across.y, 1, across.h - 1), RED);
            canvas.fill(Rect::new(down.x, y, down.w - 1, 1), RED);
        }
    }

    fn ticks_across(&self, canvas: &mut Canvas, r: Rect, scale: &Scale) {
        let font = &self.config.font;
        let from = self.to_draw(r.x, r.y).x;
        let to = self.to_draw(r.right(), r.y).x;
        for (at, major) in scale.ticks(from, to) {
            let (x, _) = self.to_window(Point::new(at, 0));
            let len = if major { r.h / 2 } else { r.h / 5 };
            canvas.fill(Rect::new(x, r.bottom() - 1 - len, 1, len), BLACK);
            if major {
                font.draw_str(canvas, x + 2, r.y + 2, &scale.label(at), BLACK);
            }
        }
    }

    fn ticks_down(&self, canvas: &mut Canvas, r: Rect, scale: &Scale) {
        let font = &self.config.font;
        let from = self.to_draw(r.x, r.bottom()).y;
        let to = self.to_draw(r.x, r.y).y;
        for (at, major) in scale.ticks(from, to) {
            let (_, y) = self.to_window(Point::new(0, at));
            let len = if major { r.w / 3 } else { r.w / 6 };
            canvas.fill(Rect::new(r.right() - 1 - len, y, len, 1), BLACK);
            if major {
                let label: String = scale.label(at).chars().take(LEFT_CHARS as usize).collect();
                font.draw_str(canvas, r.x + 2, y + 1, &label, BLACK);
            }
        }
    }

    /// What the status line measures now: the step being entered or
    /// dragged, else where the pointer is and the selection's size.
    pub(super) fn measurement(&self) -> Option<String> {
        let u = self.units;
        let n = |v: i32| u.number(f64::from(v));
        let unit = u.name();
        let size = |b: Bbox| format!("{} x {} {unit}", n(b.x1 - b.x0), n(b.y1 - b.y0));
        let degree = if self.config.font.has('°') {
            "°"
        } else {
            " deg"
        };
        let step = |from: Point, to: Point| {
            let (dx, dy) = (f64::from(to.x - from.x), f64::from(to.y - from.y));
            let degrees = dy.atan2(dx).to_degrees();
            format!(
                "dx {} dy {}  {} {unit} at {degrees:.1}{degree}",
                u.number(dx),
                u.number(dy),
                u.number(dx.hypot(dy)),
            )
        };
        match (&self.drag, &self.pending) {
            (Some(Drag::Move { from, to } | Drag::Point { from, to, .. }), _) => {
                return Some(step(*from, *to));
            }
            (Some(Drag::Scale { .. }), _) => return self.selection_box().map(size),
            (Some(_), _) => return None,
            (None, Some(Pending::Points { points, at, .. })) => {
                return points.last().map(|last| step(*last, *at));
            }
            (None, Some(Pending::Corners { from, at })) => {
                return Some(size(Bbox::new(
                    from.x.min(at.x),
                    from.y.min(at.y),
                    from.x.max(at.x),
                    from.y.max(at.y),
                )));
            }
            (None, _) => {}
        }
        let (x, y) = self
            .pointer
            .filter(|&(x, y)| self.drawing_rect().contains(x, y))?;
        let p = self.to_draw(x, y);
        let at = format!("x {} y {} {unit}", n(p.x), n(p.y));
        Some(match self.selection_box() {
            Some(b) if self.carrying.is_none() => format!("{}   {at}", size(b)),
            _ => at,
        })
    }
}

/// Where ticks go on a ruler: labelled ones a round number of units
/// apart, small ones between.
struct Scale {
    unit: Unit,
    /// Units between labelled ticks.
    major: f64,
    /// Small ticks per labelled one.
    parts: u32,
}

impl Scale {
    /// The scale for `unit` at `k` pixels per draw unit.
    fn new(unit: Unit, k: f64) -> Scale {
        let px_per_unit = k * unit.draw_units();
        let major = nice(LABEL_GAP / px_per_unit);
        let parts = [10, 5, 2, 1]
            .into_iter()
            .find(|&p| major * px_per_unit / f64::from(p) >= TICK_GAP)
            .unwrap_or(1);
        Scale { unit, major, parts }
    }

    /// Ticks between draw coordinates `from` and `to`, and whether each
    /// is labelled.
    fn ticks(&self, from: i32, to: i32) -> impl Iterator<Item = (i32, bool)> + '_ {
        let step = self.major / f64::from(self.parts) * self.unit.draw_units();
        let first = (f64::from(from) / step).floor() as i64;
        let last = (f64::from(to) / step).ceil() as i64;
        let parts = i64::from(self.parts);
        (first..=last).map(move |i| ((i as f64 * step).round() as i32, i % parts == 0))
    }

    /// The label at draw coordinate `at`, in whole steps of the unit.
    fn label(&self, at: i32) -> String {
        let value = f64::from(at) / self.unit.draw_units();
        let decimals = if self.major >= 1.0 {
            0
        } else {
            (-self.major.log10()).ceil() as usize
        };
        let text = format!("{value:.decimals$}");
        if text.starts_with('-') && text[1..].chars().all(|c| c == '0' || c == '.') {
            text[1..].into()
        } else {
            text
        }
    }
}

/// The smallest of 1, 2 or 5 times a power of ten at least `v`.
fn nice(v: f64) -> f64 {
    let power = 10f64.powf(v.log10().floor());
    [1.0, 2.0, 5.0, 10.0]
        .into_iter()
        .map(|m| m * power)
        .find(|&n| n >= v * (1.0 - 1e-9))
        .unwrap_or(10.0 * power)
}

#[cfg(test)]
mod tests {
    use super::super::{Input, run_str, test_editor};
    use super::*;

    #[test]
    fn make_default_sets_what_new_drawings_get() {
        let path = std::env::temp_dir().join(format!("drawplus-settings-{}", std::process::id()));
        let mut ed = test_editor();
        ed.config.settings.borrow_mut().path = Some(path.clone());
        run_str(&mut ed, "UNITS \"in\"");
        run_str(&mut ed, "RULERS");
        run_str(&mut ed, "GRIDSPACING \"0.1in\"");
        run_str(&mut ed, "MAKEDEFAULT");
        run_str(&mut ed, "UNITS \"cm\"");
        run_str(&mut ed, "RULERS");
        let text = std::fs::read_to_string(&path).expect("settings written");
        std::fs::remove_file(&path).expect("cleanup");
        let (kept, problems) = Settings::parse(&text);
        assert_eq!(
            (
                kept.units,
                kept.rulers,
                kept.options.grid_cm,
                problems.len()
            ),
            (Unit::In, false, false, 0)
        );
        let fresh = Editor::new(std::rc::Rc::clone(&ed.config));
        assert_eq!((fresh.units, fresh.rulers), (Unit::In, false));
        assert_eq!(
            fresh.grid_spacing_text(),
            "0.1in",
            "new drawings get the grid"
        );
    }

    #[test]
    fn a_drawing_keeps_its_settings() {
        let path = std::env::temp_dir().join(format!("drawplus-units-{},aff", std::process::id()));
        let mut ed = test_editor();
        ed.doc.path = Some(path.clone());
        run_str(&mut ed, "UNITS \"in\"");
        run_str(&mut ed, "RULERS");
        run_str(&mut ed, "LIBPANE");
        run_str(&mut ed, "QUICKSAVE");
        let config = std::rc::Rc::new(crate::config::Config::builtin());
        let reopened = Editor::open(path.clone(), config).expect("saved");
        std::fs::remove_file(&path).expect("cleanup");
        assert_eq!(
            (reopened.units, reopened.rulers, reopened.library_pane),
            (Unit::In, false, false)
        );
    }

    #[test]
    fn nice_steps() {
        let cases = [
            (0.3, 0.5),
            (1.0, 1.0),
            (1.2, 2.0),
            (3.0, 5.0),
            (7.0, 10.0),
            (0.07, 0.1),
        ];
        for (v, want) in cases {
            assert!((nice(v) - want).abs() < 1e-12, "{v} -> {}", nice(v));
        }
    }

    #[test]
    fn labels_are_round_numbers_of_the_unit() {
        let mm = Unit::Mm.draw_units();
        let scale = Scale {
            unit: Unit::Mm,
            major: 10.0,
            parts: 10,
        };
        let ticks: Vec<(i32, bool)> = scale.ticks(0, (20.0 * mm) as i32).collect();
        assert_eq!(ticks.iter().filter(|(_, major)| *major).count(), 3);
        assert_eq!(scale.label((10.0 * mm).round() as i32), "10");
        let scale = Scale {
            unit: Unit::In,
            major: 0.5,
            parts: 5,
        };
        assert_eq!(scale.label(23040), "0.5");
        assert_eq!(scale.label(-1), "0.0");
    }

    #[test]
    fn the_status_line_measures_what_is_entered() {
        let mut ed = test_editor();
        run_str(&mut ed, "TOOL \"Line\"");
        ed.handle(Input::Motion { x: 100, y: 100 });
        assert!(ed.measurement().is_some_and(|m| m.starts_with("x ")));
        ed.handle(Input::Press {
            x: 100,
            y: 100,
            button: wimp::input::Button::Select,
        });
        ed.handle(Input::Motion { x: 200, y: 100 });
        let px = Unit::Mm.number(100.0 * 512.0);
        let m = ed.measurement().expect("a step");
        assert!(
            m.contains(&format!("dx {px} dy 0.00  {px} mm at 0.0")),
            "{m}"
        );
        run_str(&mut ed, "UNITS \"in\"");
        assert!(ed.measurement().is_some_and(|m| m.contains(" in at")));
    }
}
