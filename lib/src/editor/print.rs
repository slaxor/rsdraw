// SPDX-License-Identifier: GPL-3.0-only
//! Printing: the PDF of the paper goes to the print command of the
//! settings, `lp -o print-scaling=none` unless changed, which prints it
//! at true size.

use std::process::Command;

use super::{Action, Editor};

impl Editor {
    pub(super) fn print(&mut self) -> Action {
        let command = self.config.settings.borrow().print.clone();
        let mut words = command.split_whitespace();
        let Some(program) = words.next() else {
            return self.say("No print command in the settings");
        };
        let path = std::env::temp_dir().join(format!("drawplus-print-{}.pdf", std::process::id()));
        if let Err(e) = std::fs::write(&path, self.pdf()) {
            return self.say(format!("{}: {e}", path.display()));
        }
        let run = Command::new(program).args(words).arg(&path).output();
        if let Err(e) = std::fs::remove_file(&path) {
            eprintln!("drawplus: {}: {e}", path.display());
        }
        match run {
            Ok(out) if out.status.success() => self.say(format!("Sent to {program}")),
            Ok(out) => {
                let err = String::from_utf8_lossy(&out.stderr);
                self.say(format!(
                    "{program}: {}",
                    err.lines().next().unwrap_or("failed")
                ))
            }
            Err(e) => self.say(format!("{program}: {e}")),
        }
    }
}

/// Runs real commands: `true` and `false` are Unix programs.
#[cfg(all(test, unix))]
mod tests {
    use super::super::{run_str, test_editor};

    #[test]
    fn the_print_command_gets_a_pdf() {
        let cases = [
            ("true", "Sent to true"),
            ("false", "false: failed"),
            ("drawplus-no-such-printer", "drawplus-no-such-printer: "),
            ("", "No print command in the settings"),
        ];
        for (command, said) in cases {
            let mut ed = test_editor();
            ed.config.settings.borrow_mut().print = command.into();
            run_str(&mut ed, "PRINT");
            let message = ed.message.clone().unwrap_or_default();
            assert!(message.starts_with(said), "{command}: {message}");
        }
    }
}
