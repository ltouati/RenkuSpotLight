// Copyright 2026, RenkuOS Contributors.
// SPDX-License-Identifier: MIT

//! Localization (i18n) catalog for RenkuOS Spotlight.
//! Supports RenkuOS `.catkeys` files, `LC_ALL`/`LANG` and Haiku `HMF1`
//! `Locale settings` detection via `renku_kit::detect_system_locale`, and
//! built-in catalogs so zero user-facing strings are hardcoded.

use renku_kit::{
    detect_system_locale, read_bounded_file_nofollow, safe_locale_code, user_home_dir,
};
use std::collections::HashMap;
use std::path::PathBuf;

pub const APP_SIGNATURE: &str = "application/x-vnd.RenkuOS-Spotlight";
const MAX_CATKEYS_BYTES: usize = 256 * 1024;

const CATKEYS_FR: &str = include_str!("../data/catalogs/fr.catkeys");
const CATKEYS_DE: &str = include_str!("../data/catalogs/de.catkeys");
const CATKEYS_ES: &str = include_str!("../data/catalogs/es.catkeys");
const CATKEYS_JA: &str = include_str!("../data/catalogs/ja.catkeys");

pub struct Catalog {
    strings: HashMap<String, String>,
}

impl Catalog {
    /// Detect the active RenkuOS locale (`LC_ALL`, `LC_MESSAGES`, `LANG`, or
    /// Haiku's `HMF1` `Locale settings` file) via `renku_kit::detect_system_locale`
    /// and load an external `.catkeys` catalog if installed, falling back to
    /// built-in catalogs.
    pub fn from_environment() -> Self {
        let locale = detect_system_locale(None);
        Self::for_locale(&locale)
    }

    pub fn for_locale(locale: &str) -> Self {
        let lang = safe_locale_code(locale);

        let mut catalog = match lang.as_str() {
            "fr" => Self::from_catkeys(CATKEYS_FR),
            "de" => Self::from_catkeys(CATKEYS_DE),
            "es" => Self::from_catkeys(CATKEYS_ES),
            "ja" => Self::from_catkeys(CATKEYS_JA),
            _ => Self {
                strings: HashMap::new(),
            },
        };

        // Overlay standard RenkuOS/Haiku catalog install directories onto the
        // embedded base so partial user overrides never lose built-in keys.
        let home = user_home_dir("/boot/home");
        let external_paths = [
            PathBuf::from(format!(
                "/boot/system/data/locale/catalogs/{APP_SIGNATURE}/{lang}.catkeys"
            )),
            home.join(format!(
                "config/non-packaged/data/locale/catalogs/{APP_SIGNATURE}/{lang}.catkeys"
            )),
        ];
        for path in &external_paths {
            if let Ok(content) = read_bounded_file_nofollow(path, MAX_CATKEYS_BYTES) {
                catalog.merge_catkeys(&content);
            }
        }

        catalog
    }

    /// Parse standard Haiku/RenkuOS tab-separated `.catkeys` format:
    /// Header: `1\t<Language>\t<Signature>\t<Fingerprint>`
    /// Entry:  `<source>\t<context>\t<comment>\t<translated>`
    pub fn from_catkeys(content: &str) -> Self {
        let mut catalog = Self {
            strings: HashMap::new(),
        };
        catalog.merge_catkeys(content);
        catalog
    }

    pub fn merge_catkeys(&mut self, content: &str) {
        for (idx, line) in content.lines().enumerate() {
            if idx == 0 || line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            let cols: Vec<&str> = line.split('\t').collect();
            if cols.len() >= 4 {
                let key = unescape_catkeys(cols[0]);
                let val = unescape_catkeys(cols[3]);
                if !key.is_empty() && !val.is_empty() {
                    self.strings.insert(key, val);
                }
            }
        }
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

        // Path traversal locale strings must sanitize safely to English fallback.
        let traversal = Catalog::for_locale("../../etc/passwd");
        assert_eq!(traversal.tr("CALCULATOR"), "CALCULATOR");
    }

    #[test]
    fn merges_partial_override_without_losing_base_translations() {
        let mut fr = Catalog::for_locale("fr_FR.UTF-8");
        fr.merge_catkeys("1\tFrench\tsig\t0\nCALCULATOR\tSpotlight\t\tCALC_CUSTOM\n");
        assert_eq!(fr.tr("CALCULATOR"), "CALC_CUSTOM");
        assert_eq!(
            fr.tr("Toggle Light / Dark Mode"),
            "Basculer mode clair / sombre"
        );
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

    #[test]
    fn all_five_catkeys_catalogs_have_exact_key_parity() {
        use std::collections::BTreeSet;
        const CATKEYS_EN: &str = include_str!("../data/catalogs/en.catkeys");
        let parse_keys = |name: &str, raw: &str| -> BTreeSet<String> {
            let mut keys = BTreeSet::new();
            for (idx, line) in raw.lines().enumerate() {
                if idx == 0 {
                    assert!(
                        line.contains(APP_SIGNATURE),
                        "{name}: missing signature in header"
                    );
                    continue;
                }
                assert!(!line.trim().is_empty(), "{name}: blank line at {}", idx + 1);
                let cols: Vec<&str> = line.split('\t').collect();
                assert_eq!(cols.len(), 4, "{name}: expected 4 columns at {}", idx + 1);
                assert!(
                    keys.insert(cols[0].to_string()),
                    "{name}: duplicate key {:?}",
                    cols[0]
                );
            }
            keys
        };
        let en = parse_keys("en.catkeys", CATKEYS_EN);
        for (name, raw) in [
            ("de.catkeys", CATKEYS_DE),
            ("es.catkeys", CATKEYS_ES),
            ("fr.catkeys", CATKEYS_FR),
            ("ja.catkeys", CATKEYS_JA),
        ] {
            let keys = parse_keys(name, raw);
            let missing: Vec<_> = en.difference(&keys).cloned().collect();
            let extra: Vec<_> = keys.difference(&en).cloned().collect();
            assert!(
                missing.is_empty() && extra.is_empty(),
                "{name} parity mismatch vs en.catkeys: missing={missing:?}, extra={extra:?}"
            );
        }
    }

    #[test]
    fn detect_system_locale_and_catalogs_localize_keycaps_prefs_and_have_zero_jargon() {
        assert_eq!(detect_system_locale(Some("fr_FR.UTF-8")), "fr");
        assert_eq!(detect_system_locale(Some("de-DE")), "de");
        assert_eq!(detect_system_locale(Some("es_ES.UTF-8")), "es");
        assert_eq!(detect_system_locale(Some("ja_JP.UTF-8")), "ja");
        assert_eq!(detect_system_locale(Some("../../etc/passwd")), "en");

        // Verify localized Prefs window title, keycaps, error prefix, and plain-language updates subtitle.
        let fr = Catalog::for_locale(&detect_system_locale(Some("fr_FR.UTF-8")));
        assert_eq!(fr.tr("Spotlight Preferences"), "Préférences Spotlight");
        assert_eq!(fr.tr("Enter"), "Entrée");
        assert_eq!(fr.tr("Shift+Space"), "Maj+Espace");
        assert_eq!(fr.tr("Alt+Enter"), "Alt+Entrée");
        assert_eq!(fr.tr("Esc"), "Échap");
        assert_eq!(fr.tr("Error"), "Erreur");
        assert_eq!(
            fr.tr("Packages · Check for and install system updates"),
            "Paquets · Rechercher et installer les mises à jour système"
        );

        let de = Catalog::for_locale(&detect_system_locale(Some("de_DE.UTF-8")));
        assert_eq!(de.tr("Spotlight Preferences"), "Spotlight-Einstellungen");
        assert_eq!(de.tr("Enter"), "Eingabe");
        assert_eq!(de.tr("Alt+Enter"), "Alt+Eingabe");
        assert_eq!(de.tr("Error"), "Fehler");

        let ja = Catalog::for_locale(&detect_system_locale(Some("ja_JP.UTF-8")));
        assert_eq!(ja.tr("Spotlight Preferences"), "Spotlight 設定");
        assert_eq!(ja.tr("Error"), "エラー");

        // Zero raw CLI jargon ("pkgman full-sync") or unused legacy "BFS queries" keys in any catalog.
        const CATKEYS_EN: &str = include_str!("../data/catalogs/en.catkeys");
        for (name, raw) in [
            ("en.catkeys", CATKEYS_EN),
            ("fr.catkeys", CATKEYS_FR),
            ("de.catkeys", CATKEYS_DE),
            ("es.catkeys", CATKEYS_ES),
            ("ja.catkeys", CATKEYS_JA),
        ] {
            let low = raw.to_ascii_lowercase();
            assert!(
                !low.contains("pkgman full-sync"),
                "{name} must not expose raw `pkgman full-sync` CLI jargon"
            );
            assert!(
                !low.contains("bfs queries") && !low.contains("bfs-abfragen") && !low.contains("requetes bfs"),
                "{name} must not retain unused legacy BFS queries keys"
            );
        }
    }
}
