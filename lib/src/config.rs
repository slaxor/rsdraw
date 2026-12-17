// SPDX-License-Identifier: GPL-3.0-only
//! Everything windows share: the toolkit font, key bindings, menus,
//! outline fonts, the object library and the settings.

use std::cell::RefCell;

use wimp::font::Font;
use wimp::keymap::{Keymap, KeymapError};
use wimp::menus::{MenuSet, MenusError};

use crate::fonts::Fonts;
use crate::library::Library;
use crate::render::{Pictures, Typeface};
use crate::settings::Settings;

/// Bundled keys source, overridable by the user.
pub const DEFAULT_KEYS: &str = include_str!("../assets/keys");
/// Bundled menus source, overridable by the user.
pub const DEFAULT_MENUS: &str = include_str!("../assets/menus");

/// Shared configuration.
pub struct Config {
    pub font: Font,
    /// What the Info box says.
    pub about: wimp::about::About,
    pub keys: Keymap,
    pub menus: MenuSet,
    pub fonts: Fonts,
    /// Decoded sprites and JPEGs, shared by all windows.
    pub pictures: Pictures,
    /// Named objects to place into any drawing.
    pub library: RefCell<Library>,
    /// What new windows start with, kept between runs.
    pub settings: RefCell<Settings>,
}

/// A configuration source that failed to parse.
#[derive(Debug)]
pub enum ConfigError {
    Keys(KeymapError),
    Menus(MenusError),
}

impl std::fmt::Display for ConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ConfigError::Keys(e) => e.fmt(f),
            ConfigError::Menus(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Bundled keys and menus with no outline fonts, for tests.
    pub fn builtin() -> Self {
        Self::from_sources(DEFAULT_KEYS, DEFAULT_MENUS, Fonts::none())
            .expect("bundled config is valid")
    }

    /// Builds a configuration from keys and menus sources.
    pub fn from_sources(keys: &str, menus: &str, fonts: Fonts) -> Result<Self, ConfigError> {
        Ok(Self {
            font: Font::spleen(),
            about: wimp::about!("drawplus"),
            keys: Keymap::parse(keys).map_err(ConfigError::Keys)?,
            menus: MenuSet::parse(menus, &[]).map_err(ConfigError::Menus)?,
            fonts,
            pictures: Pictures::default(),
            library: RefCell::default(),
            settings: RefCell::default(),
        })
    }

    /// What text rendering needs.
    pub fn typeface(&self) -> Typeface<'_> {
        Typeface {
            fonts: &self.fonts,
            system: self.font.base(),
            pictures: &self.pictures,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_has_window_menu() {
        let config = Config::builtin();
        assert!(config.menus.get("Draw.Window").is_some());
    }
}
