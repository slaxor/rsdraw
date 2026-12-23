// SPDX-License-Identifier: GPL-3.0-only
//! The object library, in the DrawLib format older Draw editors share: named objects kept apart
//! from any drawing, to place into drawings again and again. It is saved
//! as a DrawLib file (filetype &810): a Draw file whose objects are
//! library objects (type 100), each a name of up to 20 characters, the
//! time it was stored and the object itself. Text in library objects uses
//! the library file's font table.

use std::io;
use std::path::{Path, PathBuf};

use crate::drawfile::{self, Drawing, FontTable, Object, Opaque};
use crate::edit;

/// The filetype of library files, DrawLib.
pub const FILETYPE: u16 = 0x810;
/// Object type of a library object.
pub const KIND: u32 = 100;
/// Longest name the DrawLib format keeps.
pub const NAME_LEN: usize = 20;
/// The name and its NUL, padded to a word.
const NAME_FIELD: usize = 24;
const TIME_AT: usize = NAME_FIELD;
const OBJECT_AT: usize = NAME_FIELD + 4;

/// One named object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    /// When it was stored, in seconds since 1970.
    pub time: u32,
    pub object: Object,
}

/// Named objects and the fonts their text uses.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Library {
    /// The file it is kept in.
    pub path: Option<PathBuf>,
    fonts: FontTable,
    entries: Vec<Entry>,
}

impl Library {
    /// An empty library to be kept in `path`.
    pub fn at(path: PathBuf) -> Library {
        Library {
            path: Some(path),
            ..Library::default()
        }
    }

    /// Reads the library file at `path`.
    pub fn load(path: &Path) -> io::Result<Library> {
        let bytes = wimp::store::read(path)?;
        let mut library =
            Library::parse(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        library.path = Some(path.into());
        Ok(library)
    }

    /// Reads a library from DrawLib bytes; objects of other types are
    /// left out.
    pub fn parse(bytes: &[u8]) -> Result<Library, drawfile::Error> {
        let drawing = drawfile::parse(bytes)?;
        let mut library = Library::default();
        for object in drawing.objects {
            match object {
                Object::FontTable(t) => library.fonts = t,
                Object::Opaque(o) if o.kind == KIND => library.entries.push(entry(&o.data)?),
                _ => {}
            }
        }
        Ok(library)
    }

    /// The library as DrawLib bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let fonts = (!self.fonts.0.is_empty()).then(|| Object::FontTable(self.fonts.clone()));
        let objects: Vec<Object> = fonts
            .into_iter()
            .chain(self.entries.iter().map(stored))
            .collect();
        let bbox = edit::union(&objects).unwrap_or_default();
        drawfile::write(&Drawing {
            bbox,
            objects,
            ..Drawing::default()
        })
    }

    /// Writes the library to its file, if it has one, making the
    /// directory if needed.
    pub fn save(&self) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            wimp::store::create_dir_all(dir)?;
        }
        wimp::store::write(path, self.to_bytes())
    }

    /// The names, in the order they were stored.
    pub fn names(&self) -> Vec<&str> {
        self.entries.iter().map(|e| e.name.as_str()).collect()
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.name == name)
    }

    /// Stores `objects` (grouped when there are several) as `name`, their
    /// fonts looked up in `fonts`. Replaces an object of that name; true
    /// if it did.
    pub fn add(
        &mut self,
        name: &str,
        objects: &[Object],
        fonts: Option<&FontTable>,
        time: u32,
    ) -> Result<bool, String> {
        check_name(name)?;
        let mut object = match objects {
            [] => return Err("Nothing selected".into()),
            [one] => one.clone(),
            several => edit::group(several.to_vec()),
        };
        object.set_layer(0);
        let mut table = std::mem::take(&mut self.fonts);
        remap_fonts(&mut object, &mut |n| match fonts.and_then(|f| f.name(n)) {
            Some(font) => table.number(font),
            None => 0,
        });
        self.fonts = table;
        let entry = Entry {
            name: name.into(),
            time,
            object,
        };
        let replaced = self.entries.iter_mut().find(|e| e.name == name);
        Ok(match replaced {
            Some(old) => {
                *old = entry;
                true
            }
            None => {
                self.entries.push(entry);
                false
            }
        })
    }

    /// Removes `name`; false if there is none.
    pub fn remove(&mut self, name: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.name != name);
        self.entries.len() != before
    }

    /// Renames `from` to `to`, which must be free.
    pub fn rename(&mut self, from: &str, to: &str) -> Result<(), String> {
        check_name(to)?;
        if from != to && self.get(to).is_some() {
            return Err(format!("{to} is already in the library"));
        }
        let entry = self
            .entries
            .iter_mut()
            .find(|e| e.name == from)
            .ok_or_else(|| format!("No {from} in the library"))?;
        entry.name = to.into();
        Ok(())
    }

    /// A copy of `name` for `drawing`, its fonts added to the drawing's
    /// font table.
    pub fn instance(&self, name: &str, drawing: &mut Drawing) -> Option<Object> {
        let mut object = self.get(name)?.object.clone();
        remap_fonts(&mut object, &mut |n| match self.fonts.name(n) {
            Some(font) => crate::style::font_number(drawing, font),
            None => 0,
        });
        Some(object)
    }
}

/// Whether the DrawLib format can keep `name`, and commands can quote it.
fn check_name(name: &str) -> Result<(), String> {
    let printable = name
        .chars()
        .all(|c| c != '"' && !c.is_control() && u32::from(c) < 0x100);
    match name.chars().count() {
        0 => Err("A library object needs a name".into()),
        n if n > NAME_LEN => Err(format!("Names have at most {NAME_LEN} characters")),
        _ if !printable => Err("Names are Latin-1 without quotes".into()),
        _ => Ok(()),
    }
}

fn entry(data: &[u8]) -> Result<Entry, drawfile::Error> {
    let short = || drawfile::Error {
        offset: 0,
        msg: "library object too short".into(),
    };
    let field = data.get(..NAME_FIELD).ok_or_else(short)?;
    let len = field.iter().position(|&b| b == 0).unwrap_or(NAME_LEN);
    let time = data.get(TIME_AT..OBJECT_AT).ok_or_else(short)?;
    Ok(Entry {
        name: field[..len].iter().map(|&b| char::from(b)).collect(),
        time: u32::from_le_bytes([time[0], time[1], time[2], time[3]]),
        object: drawfile::parse_object(&data[OBJECT_AT..])?,
    })
}

fn stored(e: &Entry) -> Object {
    let mut data = vec![0; NAME_FIELD];
    let latin1: Vec<u8> = e.name.chars().map(|c| c as u32 as u8).collect();
    data[..latin1.len()].copy_from_slice(&latin1);
    data.extend_from_slice(&e.time.to_le_bytes());
    data.extend_from_slice(&drawfile::object_bytes(&e.object));
    Object::Opaque(Opaque {
        high: 0,
        kind: KIND,
        bbox: e.object.bbox().unwrap_or_default(),
        data,
    })
}

/// Renumbers the fonts of text in `object` through `map`; the system
/// font (0) stays.
fn remap_fonts(object: &mut Object, map: &mut impl FnMut(u8) -> u8) {
    match object {
        Object::Text(t) if t.font() != 0 => {
            t.style = t.style & !0xFF | u32::from(map(t.font()));
        }
        Object::Group(g) => g.objects.iter_mut().for_each(|o| remap_fonts(o, map)),
        Object::Tagged(t) => remap_fonts(&mut t.object, map),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::Point;
    use crate::style::Style;

    fn square(x: i32, y: i32) -> Object {
        Object::Path(Style::default().path(edit::rectangle(
            Point::new(x, y),
            Point::new(x + 1000, y + 1000),
        )))
    }

    fn text(font: u8) -> Object {
        Object::Text(Style::default().text(b"R1".to_vec(), Point::new(0, 0), font))
    }

    fn fonts(names: &[&str]) -> FontTable {
        FontTable((1..).zip(names.iter().map(|n| n.to_string())).collect())
    }

    #[test]
    fn names_fit_the_format() {
        let cases = [
            ("R 0805", true),
            ("abcdefghijklmnopqrst", true),
            ("abcdefghijklmnopqrstu", false),
            ("", false),
            ("say \"hi\"", false),
            ("tab\there", false),
            ("Ω", false),
            ("ÄÖÜ", true),
        ];
        for (name, ok) in cases {
            assert_eq!(check_name(name).is_ok(), ok, "{name:?}");
        }
    }

    #[test]
    fn library_objects_survive_the_file() {
        let mut lib = Library::default();
        lib.add(
            "SOT23",
            &[square(0, 0), text(1)],
            Some(&fonts(&["Trinity.Medium"])),
            7,
        )
        .expect("valid name");
        lib.add("R0805", &[square(5000, 0)], None, 9)
            .expect("valid name");
        let bytes = lib.to_bytes();
        assert_eq!(Library::parse(&bytes), Ok(lib));
        let raw = drawfile::parse(&bytes).expect("a Draw file");
        let Some(Object::Opaque(first)) = raw.objects.get(1) else {
            panic!("library object after the font table: {:?}", raw.objects);
        };
        assert_eq!(first.kind, KIND);
        assert_eq!(&first.data[..6], b"SOT23\0");
        assert_eq!(&first.data[TIME_AT..OBJECT_AT], &7u32.to_le_bytes());
    }

    #[test]
    fn fonts_follow_the_object() {
        let mut lib = Library::default();
        let from = fonts(&["Homerton.Medium", "Trinity.Medium"]);
        lib.add("label", &[text(2)], Some(&from), 0)
            .expect("valid name");
        assert_eq!(lib.fonts, fonts(&["Trinity.Medium"]));
        let mut drawing = Drawing::default();
        crate::style::font_number(&mut drawing, "Corpus.Medium");
        let Some(Object::Text(t)) = lib.instance("label", &mut drawing) else {
            panic!("a text object");
        };
        assert_eq!(
            drawing.fonts().and_then(|f| f.name(t.font())),
            Some("Trinity.Medium")
        );
        assert_eq!(t.font(), 2);
    }

    #[test]
    fn add_replace_rename_remove() {
        let mut lib = Library::default();
        assert_eq!(lib.add("a", &[square(0, 0)], None, 0), Ok(false));
        assert_eq!(lib.add("b", &[square(0, 0)], None, 0), Ok(false));
        assert_eq!(lib.add("a", &[square(9, 9)], None, 0), Ok(true));
        assert!(lib.add("c", &[], None, 0).is_err());
        assert!(lib.rename("a", "b").is_err(), "b is taken");
        assert_eq!(lib.rename("a", "c"), Ok(()));
        assert!(lib.remove("b"));
        assert!(!lib.remove("b"));
        assert_eq!(lib.names(), ["c"]);
        assert_eq!(lib.get("c").map(|e| &e.object), Some(&square(9, 9)));
    }
}
