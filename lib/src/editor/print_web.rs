// SPDX-License-Identifier: GPL-3.0-only
//! Printing in the browser: the PDF of the paper opens in a new tab,
//! whose viewer prints it. Print scaling there must be off (actual size)
//! for true size.

use super::{Action, Editor};

/// Where the PDF is kept while the tab shows it.
const PRINTED: &str = "print.pdf";

impl Editor {
    pub(super) fn print(&mut self) -> Action {
        let Some(path) = wimp::store::home().map(|home| home.join(PRINTED)) else {
            return self.say("No place to keep the PDF");
        };
        let shown = wimp::store::write(&path, self.pdf()).and_then(|()| wimp::store::show(&path));
        match shown {
            Ok(()) => self.say("PDF opened in a new tab: print it from there, actual size"),
            Err(e) => self.say(format!("{}: {e}", path.display())),
        }
    }
}
