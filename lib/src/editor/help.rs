// SPDX-License-Identifier: GPL-3.0-only
//! Help text for `--help`: mouse use, the tools, key bindings and every
//! command.

use std::fmt::Write;

use super::commands::COMMANDS;
use crate::config::Config;

const MOUSE: &str = "\
Mouse: Select (left), Menu (middle), Adjust (right), as on RISC OS.
  Menu anywhere opens the window menu; Adjust on an entry keeps it open.
  Select tool: click selects, drag moves, Adjust adds or removes objects,
  dragging empty space selects what lies inside. The handle at the bottom
  right scales, the one at the top right rotates (in 15 degree steps while
  the grid is locked). Double-click a path to edit its points: drag them,
  Adjust on a segment adds one, Delete removes the chosen one.
  Lines and curves: Select adds points; Adjust, Return or a double click
  ends; Escape abandons. Rectangles and ellipses: click two corners.
  Text: click, type, Return.
  Shift keeps lines, moves and dragged points at multiples of 45 degrees
  and makes rectangles and ellipses square.
  Library pane: Select on a picture picks the object up; in the drawing
  Select places a copy, Adjust places another, R turns it a quarter
  anticlockwise, Shift-R clockwise; Menu on a picture renames or deletes
  it.
";

/// The help text for `config`.
pub fn text(config: &Config) -> String {
    let mut out = String::from(MOUSE);
    out.push_str("\nKeys:\n");
    for (stroke, calls) in config.keys.bindings() {
        let calls = wimp::command::render(calls);
        writeln!(out, "  {:<10} {calls}", stroke.to_string()).expect("writing to a String");
    }
    out.push_str("\nCommands (keys and menus files in ~/.config/drawplus):\n");
    for c in COMMANDS {
        writeln!(out, "  {:<12} {}", c.name, c.help).expect("writing to a String");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_keys_and_commands() {
        let text = text(&Config::builtin());
        let cases = ["  cZ         UNDO", "  FLIP         Mirror", "Mouse:"];
        for want in cases {
            assert!(text.contains(want), "missing {want:?} in\n{text}");
        }
    }
}
