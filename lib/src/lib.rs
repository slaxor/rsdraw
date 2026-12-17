// SPDX-License-Identifier: GPL-3.0-only
//! drawplus: a RISC OS Draw style vector editor core, toolkit independent.
//!
//! [`drawfile`] reads and writes Draw files, [`render`] draws them with
//! anti-aliasing, [`edit`] changes objects, [`document`] keeps history.

pub mod config;
pub mod docsettings;
pub mod document;
pub mod drawfile;
pub mod edit;
pub mod editor;
pub mod fonts;
pub mod images;
pub mod layers;
pub mod library;
pub mod pdf;
pub mod png;
pub mod points;
pub mod render;
pub mod settings;
pub mod style;
pub mod svg;
pub mod text;
pub mod textarea;
pub mod units;
pub mod vector;
pub mod view;
