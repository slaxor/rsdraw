// SPDX-License-Identifier: GPL-3.0-only
//! A drawing being edited: where it is saved, whether it changed, and
//! undo history as whole snapshots (drawings are small).

use std::io;
use std::path::PathBuf;

use crate::drawfile::{self, Drawing};
use crate::edit;

const UNDO_LIMIT: usize = 100;

/// A drawing with its file and history.
#[derive(Default)]
pub struct Document {
    pub drawing: Drawing,
    pub path: Option<PathBuf>,
    version: u64,
    saved: u64,
    undo: Vec<(Drawing, u64)>,
    redo: Vec<(Drawing, u64)>,
    edits: u64,
}

impl Document {
    /// Reads a Draw file.
    pub fn open(path: PathBuf) -> io::Result<Document> {
        let bytes = wimp::store::read(&path)?;
        let drawing =
            drawfile::parse(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        Ok(Document {
            drawing,
            path: Some(path),
            ..Document::default()
        })
    }

    /// A drawing kept from an earlier run, from `path` or not, with
    /// unsaved changes or not. Without its history.
    pub fn kept(drawing: Drawing, path: Option<PathBuf>, modified: bool) -> Document {
        let version = u64::from(modified);
        Document {
            drawing,
            path,
            version,
            edits: version,
            ..Document::default()
        }
    }

    /// Whether there are unsaved changes.
    pub fn modified(&self) -> bool {
        self.version != self.saved
    }

    /// Changes the drawing through `change`, recording it for undo.
    pub fn edit(&mut self, change: impl FnOnce(&mut Drawing)) {
        self.undo.push((self.drawing.clone(), self.version));
        if self.undo.len() > UNDO_LIMIT {
            self.undo.remove(0);
        }
        self.redo.clear();
        change(&mut self.drawing);
        self.edits += 1;
        self.version = self.edits;
    }

    /// Goes back one edit; false if there is none.
    pub fn undo(&mut self) -> bool {
        Self::step(
            &mut self.undo,
            &mut self.redo,
            &mut self.drawing,
            &mut self.version,
        )
    }

    /// Redoes an undone edit; false if there is none.
    pub fn redo(&mut self) -> bool {
        Self::step(
            &mut self.redo,
            &mut self.undo,
            &mut self.drawing,
            &mut self.version,
        )
    }

    fn step(
        from: &mut Vec<(Drawing, u64)>,
        to: &mut Vec<(Drawing, u64)>,
        drawing: &mut Drawing,
        version: &mut u64,
    ) -> bool {
        let Some((d, v)) = from.pop() else {
            return false;
        };
        to.push((std::mem::replace(drawing, d), *version));
        *version = v;
        true
    }

    /// Writes the drawing to its file, its box fitted to the objects.
    pub fn save(&mut self) -> io::Result<PathBuf> {
        let path = self
            .path
            .clone()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no file name"))?;
        if let Some(b) = edit::union(&self.drawing.objects) {
            self.drawing.bbox = b;
        }
        wimp::store::write(&path, drawfile::write(&self.drawing))?;
        self.saved = self.version;
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::drawfile::{Bbox, Object, Opaque};

    fn sprite(x: i32) -> Object {
        Object::Opaque(Opaque {
            high: 0,
            kind: 5,
            bbox: Bbox::new(x, 0, x + 10, 10),
            data: Vec::new(),
        })
    }

    #[test]
    fn undo_and_redo_restore_drawings_and_the_modified_flag() {
        let mut doc = Document::default();
        doc.edit(|d| d.objects.push(sprite(0)));
        doc.edit(|d| d.objects.push(sprite(20)));
        type Step = fn(&mut Document) -> bool;
        let steps: [(Step, bool, usize, bool); 5] = [
            (Document::undo, true, 1, true),
            (Document::undo, true, 0, false),
            (Document::undo, false, 0, false),
            (Document::redo, true, 1, true),
            (Document::redo, true, 2, true),
        ];
        for (i, (step, done, objects, modified)) in steps.into_iter().enumerate() {
            assert_eq!(step(&mut doc), done, "step {i}");
            assert_eq!(
                (doc.drawing.objects.len(), doc.modified()),
                (objects, modified),
                "step {i}"
            );
        }
    }

    #[test]
    fn saving_fits_the_box_and_clears_modified() {
        let path = std::env::temp_dir().join(format!("drawplus-save-{},aff", std::process::id()));
        let mut doc = Document {
            path: Some(path.clone()),
            ..Document::default()
        };
        doc.edit(|d| d.objects.extend([sprite(0), sprite(20)]));
        assert!(doc.modified());
        doc.save().expect("saves");
        assert!(!doc.modified());
        let reopened = Document::open(path.clone()).expect("opens");
        std::fs::remove_file(&path).expect("cleanup");
        assert_eq!(reopened.drawing.bbox, Bbox::new(0, 0, 30, 10));
        assert_eq!(reopened.drawing.objects, doc.drawing.objects);
        doc.undo();
        assert!(doc.modified(), "undoing past the save");
    }
}
