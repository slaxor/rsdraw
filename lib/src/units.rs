// SPDX-License-Identifier: GPL-3.0-only
//! Units for rulers, measurements and grid spacing: millimetres,
//! centimetres, inches and points, and lengths typed with them.

use crate::drawfile::UNITS_PER_INCH;

/// A unit of length.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Unit {
    #[default]
    Mm,
    Cm,
    In,
    Pt,
}

impl Unit {
    pub const ALL: [Unit; 4] = [Unit::Mm, Unit::Cm, Unit::In, Unit::Pt];

    /// Draw units in one of this unit.
    pub fn draw_units(self) -> f64 {
        let inch = f64::from(UNITS_PER_INCH);
        match self {
            Unit::Mm => inch / 25.4,
            Unit::Cm => inch / 2.54,
            Unit::In => inch,
            Unit::Pt => inch / 72.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Unit::Mm => "mm",
            Unit::Cm => "cm",
            Unit::In => "in",
            Unit::Pt => "pt",
        }
    }

    pub fn parse(s: &str) -> Option<Unit> {
        Unit::ALL
            .into_iter()
            .find(|u| u.name().eq_ignore_ascii_case(s.trim()))
    }

    /// Decimals worth showing: about a hundredth of a millimetre.
    fn decimals(self) -> usize {
        match self {
            Unit::Mm | Unit::Pt => 2,
            Unit::Cm | Unit::In => 3,
        }
    }

    /// `draw` draw units in this unit, without the unit's name.
    pub fn number(self, draw: f64) -> String {
        let text = format!("{:.*}", self.decimals(), draw / self.draw_units());
        if text.starts_with("-0") && text.trim_matches(['-', '0', '.']).is_empty() {
            text[1..].into()
        } else {
            text
        }
    }

    /// `draw` draw units in this unit, with the unit's name.
    pub fn format(self, draw: f64) -> String {
        format!("{} {}", self.number(draw), self.name())
    }
}

/// A length typed as a number with an optional unit, `2.54mm`, `0.1 in`;
/// a bare number is in `default`. The number and the unit it is in.
pub fn parse_length(s: &str, default: Unit) -> Option<(f64, Unit)> {
    let s = s.trim();
    let split = s.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(s.len());
    let value: f64 = s[..split].trim().parse().ok()?;
    let unit = match s[split..].trim() {
        "" => default,
        name => Unit::parse(name)?,
    };
    (value.is_finite() && value > 0.0).then_some((value, unit))
}

/// A grid spacing as Draw's options object keeps it: in centimetres
/// (`true`) or inches.
pub fn grid_spacing(value: f64, unit: Unit) -> (f64, bool) {
    match unit {
        Unit::Mm => (value / 10.0, true),
        Unit::Cm => (value, true),
        Unit::In => (value, false),
        Unit::Pt => (value / 72.0, false),
    }
}

/// A grid spacing from Draw's options as typed: `10mm`, `0.1in`.
pub fn grid_text(spacing: f64, cm: bool) -> String {
    let (value, unit) = if cm {
        (spacing * 10.0, Unit::Mm)
    } else {
        (spacing, Unit::In)
    };
    let text = format!("{value:.4}");
    format!(
        "{}{}",
        text.trim_end_matches('0').trim_end_matches('.'),
        unit.name()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lengths() {
        let cases = [
            ("2.54mm", Some((2.54, Unit::Mm))),
            ("0.1 in", Some((0.1, Unit::In))),
            ("1CM", Some((1.0, Unit::Cm))),
            ("5", Some((5.0, Unit::Pt))),
            ("0", None),
            ("-1mm", None),
            ("1 furlong", None),
            ("mm", None),
        ];
        for (text, want) in cases {
            assert_eq!(parse_length(text, Unit::Pt), want, "{text}");
        }
    }

    #[test]
    fn grid_spacings() {
        let cases = [
            ((2.54, Unit::Mm), (0.254, true), "2.54mm"),
            ((1.0, Unit::Cm), (1.0, true), "10mm"),
            ((0.1, Unit::In), (0.1, false), "0.1in"),
            ((36.0, Unit::Pt), (0.5, false), "0.5in"),
        ];
        for ((value, unit), stored, text) in cases {
            assert_eq!(grid_spacing(value, unit), stored);
            assert_eq!(grid_text(stored.0, stored.1), text);
        }
    }

    #[test]
    fn formatting() {
        let inch = f64::from(UNITS_PER_INCH);
        let cases = [
            (Unit::Mm, inch, "25.40 mm"),
            (Unit::Cm, inch, "2.540 cm"),
            (Unit::In, inch / 10.0, "0.100 in"),
            (Unit::Pt, inch, "72.00 pt"),
            (Unit::Mm, -1.0, "0.00 mm"),
            (Unit::Mm, -inch, "-25.40 mm"),
        ];
        for (unit, draw, want) in cases {
            assert_eq!(unit.format(draw), want);
        }
    }
}
