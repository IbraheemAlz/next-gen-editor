//! Number formats ([MS-OSHARED] 2.2.1.3 `MSONFC`): how page numbers, list
//! levels and note marks are written.

/// The formats by value, as `ST_NumberFormat` names them.
const TOKENS: [&str; 0x3C] = [
    "decimal",
    "upperRoman",
    "lowerRoman",
    "upperLetter",
    "lowerLetter",
    "ordinal",
    "cardinalText",
    "ordinalText",
    "hex",
    "chicago",
    "ideographDigital",
    "japaneseCounting",
    "aiueo",
    "iroha",
    "decimalFullWidth",
    "decimalHalfWidth",
    "japaneseLegal",
    "japaneseDigitalTenThousand",
    "decimalEnclosedCircle",
    "decimalFullWidth2",
    "aiueoFullWidth",
    "irohaFullWidth",
    "decimalZero",
    "bullet",
    "ganada",
    "chosung",
    "decimalEnclosedFullstop",
    "decimalEnclosedParen",
    "decimalEnclosedCircleChinese",
    "ideographEnclosedCircle",
    "ideographTraditional",
    "ideographZodiac",
    "ideographZodiacTraditional",
    "taiwaneseCounting",
    "ideographLegalTraditional",
    "taiwaneseCountingThousand",
    "taiwaneseDigital",
    "chineseCounting",
    "chineseLegalSimplified",
    "chineseCountingThousand",
    "decimal",
    "koreanDigital",
    "koreanCounting",
    "koreanLegal",
    "koreanDigital2",
    "hebrew1",
    "arabicAlpha",
    "hebrew2",
    "arabicAbjad",
    "hindiVowels",
    "hindiConsonants",
    "hindiNumbers",
    "hindiCounting",
    "thaiLetters",
    "thaiNumbers",
    "thaiCounting",
    "vietnameseCounting",
    "numberInDash",
    "russianLower",
    "russianUpper",
];
/// No number at all.
const NONE: u8 = 0xFF;

/// The `ST_NumberFormat` token of `nfc`; a value the format does not define
/// is decimal, what Word shows for it.
pub(crate) fn token(nfc: u8) -> &'static str {
    match nfc {
        NONE => "none",
        nfc => TOKENS.get(usize::from(nfc)).copied().unwrap_or("decimal"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_format_has_its_name() {
        assert_eq!(TOKENS.len(), 0x3C);
        for (nfc, name) in [
            (0x02, "lowerRoman"),
            (0x17, "bullet"),
            (0x2E, "arabicAlpha"),
            (0x30, "arabicAbjad"),
            (0x3B, "russianUpper"),
            (0x3C, "decimal"),
            (0xFF, "none"),
        ] {
            assert_eq!(token(nfc), name, "{nfc:#04x}");
        }
        /* Every name is one the engine knows by itself. */
        for nfc in 0..0x3C {
            assert_eq!(
                engine::PageNumFormat::from_token(token(nfc)).token(),
                token(nfc)
            );
        }
    }
}
