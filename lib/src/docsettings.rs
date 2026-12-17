// SPDX-License-Identifier: GPL-3.0-only
//! Settings that belong to a drawing, kept inside its Draw file in an
//! object of drawplus' own (type [`KIND`]) that other programs skip as
//! an unknown object: `name value` lines like the settings file. Paper,
//! grid and zoom live in Draw's own options object instead. What a
//! drawing does not set comes from the defaults.

use crate::drawfile::{Bbox, Drawing, Object, Opaque};
use crate::units::Unit;

/// Object type of the settings object. Not registered with RISC OS
/// Open; next to the layer names object.
pub const KIND: u32 = 0x4D;

/// What a drawing keeps about how it is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DocSettings {
    /// Units of rulers and measurements.
    pub units: Option<Unit>,
    pub rulers: Option<bool>,
    /// The library pane beside the drawing.
    pub library: Option<bool>,
}

impl DocSettings {
    /// The settings stored in `d`; unknown lines are skipped.
    pub fn from_drawing(d: &Drawing) -> DocSettings {
        let mut s = DocSettings::default();
        let Some(data) = d.objects.iter().find_map(|o| match o {
            Object::Opaque(o) if o.kind == KIND => Some(&o.data),
            _ => None,
        }) else {
            return s;
        };
        let text: String = data
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect();
        let on = |value: &str| match value {
            "on" => Some(true),
            "off" => Some(false),
            _ => None,
        };
        for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
            match name {
                "units" => s.units = Unit::parse(value),
                "rulers" => s.rulers = on(value),
                "library" => s.library = on(value),
                _ => {}
            }
        }
        s
    }

    /// Writes the settings into `d`, adding the object after the font
    /// table and options when there is something to keep; returns where
    /// it was added.
    pub fn store(&self, d: &mut Drawing) -> Option<usize> {
        let data = self.to_bytes();
        let existing = d.objects.iter_mut().find_map(|o| match o {
            Object::Opaque(o) if o.kind == KIND => Some(o),
            _ => None,
        });
        if let Some(o) = existing {
            o.data = data;
            return None;
        }
        if *self == DocSettings::default() {
            return None;
        }
        let at = d
            .objects
            .iter()
            .position(|o| !matches!(o, Object::FontTable(_)) && crate::edit::selectable(o))
            .unwrap_or(d.objects.len());
        d.objects.insert(
            at,
            Object::Opaque(Opaque {
                high: 0,
                kind: KIND,
                bbox: Bbox::default(),
                data,
            }),
        );
        Some(at)
    }

    /// The lines, NUL terminated and padded to a word.
    fn to_bytes(self) -> Vec<u8> {
        let on = |b: bool| if b { "on" } else { "off" };
        let lines = [
            ("units", self.units.map(Unit::name)),
            ("rulers", self.rulers.map(on)),
            ("library", self.library.map(on)),
        ];
        let mut text = String::new();
        for (name, value) in lines {
            if let Some(value) = value {
                text.push_str(&format!("{name} {value}\n"));
            }
        }
        let mut data = text.into_bytes();
        data.push(0);
        data.resize(data.len().next_multiple_of(4), 0);
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile;

    #[test]
    fn settings_survive_the_file() {
        let cases = [
            DocSettings::default(),
            DocSettings {
                units: Some(Unit::In),
                ..DocSettings::default()
            },
            DocSettings {
                units: Some(Unit::Mm),
                rulers: Some(false),
                library: Some(true),
            },
        ];
        for settings in cases {
            let mut d = Drawing::default();
            settings.store(&mut d);
            let read = drawfile::parse(&drawfile::write(&d)).expect("a Draw file");
            assert_eq!(DocSettings::from_drawing(&read), settings);
        }
    }

    #[test]
    fn plain_drawings_get_no_object() {
        let mut d = Drawing::default();
        assert_eq!(DocSettings::default().store(&mut d), None);
        assert!(d.objects.is_empty());
    }
}
