// SPDX-License-Identifier: GPL-3.0-only
//! Reads Draw files and checks that writing them back loses nothing:
//! `cargo run -p drawplus --example roundtrip -- file...`. Bytes may only
//! differ in the padding after strings, which RISC OS Draw leaves unset.

use std::process::ExitCode;

fn main() -> ExitCode {
    let mut failed = false;
    for path in std::env::args().skip(1) {
        let result = std::fs::read(&path)
            .map_err(|e| e.to_string())
            .and_then(|bytes| check(&bytes));
        match result {
            Ok(summary) => println!("{path}: {summary}"),
            Err(e) => {
                eprintln!("{path}: {e}");
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn check(bytes: &[u8]) -> Result<String, String> {
    let drawing = drawplus::drawfile::parse(bytes).map_err(|e| e.to_string())?;
    let written = drawplus::drawfile::write(&drawing);
    let reread = drawplus::drawfile::parse(&written).map_err(|e| e.to_string())?;
    if reread != drawing {
        return Err("objects change when written".into());
    }
    let count = drawing.objects.len();
    Ok(if written == bytes {
        format!("{count} objects, identical")
    } else {
        format!("{count} objects, same content")
    })
}
