//! Issue #881 — the character a document writes in front of its decimals:
//! what a decimal tab stop aligns its numbers at (`layout::tabs`).
//!
//! Word saves it as `<w:decimalSymbol>` in `settings.xml` (ECMA-376
//! §17.15.1.23), read into [`DocumentSettings::decimal_symbol`]. A document
//! without one — written by another program, or typed here — goes by the
//! language of its text.

use crate::DocumentSettings;

/// The languages that write `3,14` (the `decimal` symbol of Unicode CLDR for
/// the language's Latin digits), as primary language subtags.
const COMMA_LANGUAGES: [&str; 47] = [
    "af", "az", "be", "bg", "bs", "ca", "cs", "da", "de", "el", "es", "et", "eu", "fi", "fo", "fr",
    "gl", "hr", "hu", "hy", "id", "is", "it", "ka", "kk", "ky", "lt", "lv", "mk", "nb", "nl", "nn",
    "no", "pl", "pt", "ro", "ru", "sk", "sl", "sq", "sr", "sv", "tk", "tr", "uk", "uz", "vi",
];

/// Regions that write it the other way round than their language does:
/// Switzerland and Liechtenstein, the Spanish of North and Central America
/// (`3.14`), the Arabic of the Maghreb (`3,14`).
const REGIONS: [(&str, &[&str], char); 4] = [
    ("de", &["CH", "LI"], '.'),
    ("it", &["CH"], '.'),
    (
        "es",
        &[
            "419", "CU", "DO", "GT", "HN", "MX", "NI", "PA", "PE", "PR", "SV", "US",
        ],
        '.',
    ),
    ("ar", &["DZ", "EH", "LY", "MA", "MR", "TN"], ','),
];

/// The decimal sign of a language tag (`de-DE`, `en_US`, `ar`); a point for
/// one that says nothing.
pub fn decimal_sign_of_language(tag: Option<&str>) -> char {
    let mut parts = tag.unwrap_or_default().split(['-', '_']);
    let language = parts.next().unwrap_or_default().to_ascii_lowercase();
    let region = parts
        .find(|p| matches!(p.len(), 2 | 3))
        .map(str::to_ascii_uppercase);
    if let Some(region) = region
        && let Some((_, _, sign)) = REGIONS
            .iter()
            .find(|(l, regions, _)| *l == language && regions.contains(&region.as_str()))
    {
        return *sign;
    }
    if COMMA_LANGUAGES.contains(&language.as_str()) {
        ','
    } else {
        '.'
    }
}

impl DocumentSettings {
    /// Issue #881 — THE decimal sign of the document: its own
    /// `<w:decimalSymbol>`, else that of `language`, the language of its
    /// text.
    pub fn decimal_sign(&self, language: Option<&str>) -> char {
        self.decimal_symbol
            .unwrap_or_else(|| decimal_sign_of_language(language))
    }
}

/// What `<w:decimalSymbol w:val>` may name: one mark. A letter, a digit or
/// white space inside a number is no sign, and neither are two characters.
pub fn decimal_symbol_from(value: &str) -> Option<char> {
    let mut chars = value.chars();
    let sign = chars.next()?;
    let mark = !sign.is_alphanumeric() && !sign.is_whitespace() && !sign.is_control();
    (mark && chars.next().is_none()).then_some(sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_language_decides_where_the_document_says_nothing() {
        for (tag, sign) in [
            ("en-US", '.'),
            ("ar-SA", '.'),
            ("ar", '.'),
            ("zh-Hans-CN", '.'),
            ("de-DE", ','),
            ("de", ','),
            ("DE_at", ','),
            ("de-CH", '.'),
            ("fr-CH", ','),
            ("es-ES", ','),
            ("es-MX", '.'),
            ("es-419", '.'),
            ("pt-BR", ','),
            ("sr-Latn-RS", ','),
            ("ar-MA", ','),
            ("", '.'),
        ] {
            assert_eq!(decimal_sign_of_language(Some(tag)), sign, "{tag}");
        }
        assert_eq!(decimal_sign_of_language(None), '.');
        let mut settings = DocumentSettings::default();
        assert_eq!(settings.decimal_sign(Some("de-DE")), ',');
        settings.decimal_symbol = Some('.');
        assert_eq!(settings.decimal_sign(Some("de-DE")), '.', "its own wins");
    }

    #[test]
    fn only_one_mark_is_a_sign() {
        for value in [".", ",", "\u{066B}", "·", "'"] {
            assert_eq!(decimal_symbol_from(value), value.chars().next());
        }
        for value in ["", " ", "..", "x", "5", "\u{1}"] {
            assert_eq!(decimal_symbol_from(value), None, "{value:?}");
        }
    }
}
