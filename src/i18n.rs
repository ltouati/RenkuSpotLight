// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Localization (i18n) catalog for RenkuOS Spotlight.
//! Supports RenkuOS `.catkeys` files, `LC_ALL`/`LANG` locale detection, and
//! built-in catalogs so zero user-facing strings are hardcoded.

use std::collections::HashMap;
use std::path::Path;

pub const APP_SIGNATURE: &str = "application/x-vnd.RenkuOS-Spotlight";

const CATKEYS_FR: &str = include_str!("../data/catalogs/fr.catkeys");
const CATKEYS_DE: &str = include_str!("../data/catalogs/de.catkeys");
const CATKEYS_ES: &str = include_str!("../data/catalogs/es.catkeys");
const CATKEYS_JA: &str = include_str!("../data/catalogs/ja.catkeys");

pub struct Catalog {
    strings: HashMap<String, String>,
}

impl Catalog {
    /// Detect the active RenkuOS locale (`LC_ALL`, `LC_MESSAGES`, `LANG`) and load
    /// an external `.catkeys` catalog if installed, falling back to built-in catalogs.
    pub fn from_environment() -> Self {
        let locale = std::env::var("LC_ALL")
            .or_else(|_| std::env::var("LC_MESSAGES"))
            .or_else(|_| std::env::var("LANG"))
            .unwrap_or_else(|_| "en_US.UTF-8".to_string());
        Self::for_locale(&locale)
    }

    pub fn for_locale(locale: &str) -> Self {
        let lang = locale
            .split(['_', '-', '.'])
            .next()
            .unwrap_or("en")
            .to_ascii_lowercase();

        // Check standard RenkuOS/Haiku catalog install directories first.
        let external_paths = [
            format!("/boot/system/data/locale/catalogs/{}/{}.catkeys", APP_SIGNATURE, lang),
            format!(
                "/boot/home/config/non-packaged/data/locale/catalogs/{}/{}.catkeys",
                APP_SIGNATURE, lang
            ),
        ];
        for path in &external_paths {
            if let Ok(content) = std::fs::read_to_string(Path::new(path)) {
                return Self::from_catkeys(&content);
            }
        }

        match lang.as_str() {
            "fr" => Self::from_catkeys(CATKEYS_FR),
            "de" => Self::from_catkeys(CATKEYS_DE),
            "es" => Self::from_catkeys(CATKEYS_ES),
            "ja" => Self::from_catkeys(CATKEYS_JA),
            _ => Self {
                strings: HashMap::new(),
            },
        }
    }

    /// Parse standard Haiku/RenkuOS tab-separated `.catkeys` format:
    /// Header: `1\t<Language>\t<Signature>\t<Fingerprint>`
    /// Entry:  `<source>\t<context>\t<comment>\t<translated>`
    pub fn from_catkeys(content: &str) -> Self {
        let mut strings = HashMap::new();
        for (idx, line) in content.lines().enumerate() {
            if idx == 0 || line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                let key = unescape_catkeys(cols[0]);
                let val = unescape_catkeys(cols[3]);
                if !key.is_empty() && !val.is_empty() {
                    strings.insert(key, val);
                }
            }
        }
        Self { strings }
    }

    pub fn tr<'a>(&'a self, key: &'a str) -> &'a str {
        self.strings.get(key).map(String::as_str).unwrap_or(key)
    }
}

fn unescape_catkeys(s: &str) -> String {
    s.replace("\\n", "\n").replace("\\t", "\t")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_builtin_locales_and_falls_back_to_english() {
        let fr = Catalog::for_locale("fr_FR.UTF-8");
        assert_eq!(fr.tr("APPLICATIONS"), "APPLICATIONS");
        assert_eq!(fr.tr("CALCULATOR"), "CALCULATRICE");
        assert_eq!(
            fr.tr("Toggle Light / Dark Mode"),
            "Basculer mode clair / sombre"
        );

        let unknown = Catalog::for_locale("xx_XX");
        assert_eq!(unknown.tr("CALCULATOR"), "CALCULATOR");
    }

    #[test]
    fn parses_haiku_catkeys_format() {
        let sample = "1\tEnglish\tapplication/x-vnd.RenkuOS-Spotlight\t0\n\
                      CALCULATOR\tSpotlight\t\tRECHNER\n\
                      ACTIONS\tSpotlight\t\tAKTIONEN\n";
        let cat = Catalog::from_catkeys(sample);
        assert_eq!(cat.tr("CALCULATOR"), "RECHNER");
        assert_eq!(cat.tr("ACTIONS"), "AKTIONEN");
    }
}
