//! Issue #782 — the language a DATE / TIME field writes its month names,
//! weekday names and AM / PM designator in.
//!
//! Word takes it from the language of the field RESULT's run: `w:lang
//! w:val` for Latin text, `w:lang w:bidi` for complex-script text (ECMA-376
//! §17.3.2.20), each cascading through the document defaults and the styles.
//! [`StyleCascade::field_language`] is the ONE resolution (the paginator's
//! live display, F9, the save restamp and `InsertField` all ask it);
//! [`DateLanguage::for_tag`] maps the tag to a name table.
//!
//! **Languages.** Arabic (every `ar-*` region) and English; any other
//! language still writes the English names it wrote before (issue #828).
//!
//! **Data.** The Arabic names are the `format` / `wide` forms of Unicode
//! CLDR 48 (`cldr-dates-full/main/ar*/ca-gregorian.json`; Unicode License
//! V3, see `THIRD-PARTY-NOTICES.md`). CLDR gives the Arabic locales five
//! month sets ([`ArabicMonths`]), one weekday set and one pair of
//! designators, and no shorter `abbreviated` form: `MMM` / `ddd` write the
//! whole name (cutting an Arabic name after three letters, the English
//! rule, would not be a word).
//!
//! **Digits** are always written as ASCII `0`-`9`. Which digit SHAPES an
//! Arabic document shows is a setting of the application that displays it
//! (Word: `Options.ArabicNumeral`, "Arabic" / "Hindi" / "Context"), never
//! something the stored text carries.

use std::ops::Range;

use crate::{
    Field, Lang, Paragraph, SpanStyle, StyleCascade, TextDirection, ThemeFontLang, TypedField,
};

/// The language of a DATE / TIME field's names (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DateLanguage {
    /// English — also the fallback for a language with no table here.
    #[default]
    English,
    Arabic(ArabicMonths),
}

/// Which Gregorian month names an Arabic locale uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ArabicMonths {
    /// يناير … ديسمبر: `ar`, `ar-SA`, the Gulf, Egypt, Sudan, Libya, Yemen.
    #[default]
    Standard,
    /// كانون الثاني … كانون الأول: Syria, Jordan, Lebanon, Palestine, Iraq.
    Levant,
    /// جانفي … ديسمبر: Algeria, Tunisia.
    AlgeriaTunisia,
    /// يناير … دجنبر: Morocco.
    Morocco,
    /// يناير … دجمبر: Mauritania.
    Mauritania,
}

/// English month names (ECMA-376 §17.16.4.1 `MMMM`).
const ENGLISH_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// English weekday names, Sunday first (`dddd`).
const ENGLISH_WEEKDAYS: [&str; 7] = [
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
];

/// CLDR 48 `ar` (and every region with no set of its own).
const ARABIC_MONTHS: [&str; 12] = [
    "يناير",
    "فبراير",
    "مارس",
    "أبريل",
    "مايو",
    "يونيو",
    "يوليو",
    "أغسطس",
    "سبتمبر",
    "أكتوبر",
    "نوفمبر",
    "ديسمبر",
];

/// CLDR 48 `ar-SY` / `ar-JO` / `ar-LB` / `ar-PS` / `ar-IQ`.
const LEVANT_MONTHS: [&str; 12] = [
    "كانون الثاني",
    "شباط",
    "آذار",
    "نيسان",
    "أيار",
    "حزيران",
    "تموز",
    "آب",
    "أيلول",
    "تشرين الأول",
    "تشرين الثاني",
    "كانون الأول",
];

/// CLDR 48 `ar-DZ` / `ar-TN`.
const ALGERIA_TUNISIA_MONTHS: [&str; 12] = [
    "جانفي",
    "فيفري",
    "مارس",
    "أفريل",
    "ماي",
    "جوان",
    "جويلية",
    "أوت",
    "سبتمبر",
    "أكتوبر",
    "نوفمبر",
    "ديسمبر",
];

/// CLDR 48 `ar-MA`.
const MOROCCO_MONTHS: [&str; 12] = [
    "يناير",
    "فبراير",
    "مارس",
    "أبريل",
    "ماي",
    "يونيو",
    "يوليوز",
    "غشت",
    "شتنبر",
    "أكتوبر",
    "نونبر",
    "دجنبر",
];

/// CLDR 48 `ar-MR`.
const MAURITANIA_MONTHS: [&str; 12] = [
    "يناير",
    "فبراير",
    "مارس",
    "إبريل",
    "مايو",
    "يونيو",
    "يوليو",
    "أغشت",
    "شتمبر",
    "أكتوبر",
    "نوفمبر",
    "دجمبر",
];

/// CLDR 48 weekday names of every Arabic locale, Sunday first.
const ARABIC_WEEKDAYS: [&str; 7] = [
    "الأحد",
    "الاثنين",
    "الثلاثاء",
    "الأربعاء",
    "الخميس",
    "الجمعة",
    "السبت",
];

impl DateLanguage {
    /// The language a BCP 47 `tag` (`ar-SA`, `en-US`, a bare `ar`) writes
    /// date names in. A language without a table falls back to English.
    pub fn for_tag(tag: &str) -> DateLanguage {
        let mut parts = tag.trim().split(['-', '_']);
        if !parts.next().is_some_and(|l| l.eq_ignore_ascii_case("ar")) {
            return DateLanguage::English;
        }
        /* The region is the first two-letter subtag (a script subtag,
        `ar-Arab-SY`, has four). */
        let region = parts
            .find(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_alphabetic()))
            .map(str::to_ascii_uppercase);
        DateLanguage::Arabic(match region.as_deref() {
            Some("SY" | "JO" | "LB" | "PS" | "IQ") => ArabicMonths::Levant,
            Some("DZ" | "TN") => ArabicMonths::AlgeriaTunisia,
            Some("MA") => ArabicMonths::Morocco,
            Some("MR") => ArabicMonths::Mauritania,
            _ => ArabicMonths::Standard,
        })
    }

    /// The language's primary subtag.
    pub fn tag(self) -> &'static str {
        match self {
            DateLanguage::English => "en",
            DateLanguage::Arabic(_) => "ar",
        }
    }

    /// The name of `month` (1-based), abbreviated for `MMM`; `None` for a
    /// month outside `1..=12`.
    pub fn month_name(self, month: u32, abbreviated: bool) -> Option<&'static str> {
        let table = match self {
            DateLanguage::English => &ENGLISH_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Standard) => &ARABIC_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Levant) => &LEVANT_MONTHS,
            DateLanguage::Arabic(ArabicMonths::AlgeriaTunisia) => &ALGERIA_TUNISIA_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Morocco) => &MOROCCO_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Mauritania) => &MAURITANIA_MONTHS,
        };
        let name = *table.get(usize::try_from(month.checked_sub(1)?).ok()?)?;
        Some(self.shorten(name, abbreviated))
    }

    /// The name of `weekday` (`0` = Sunday), abbreviated for `ddd`.
    pub fn weekday_name(self, weekday: usize, abbreviated: bool) -> Option<&'static str> {
        let table = match self {
            DateLanguage::English => &ENGLISH_WEEKDAYS,
            DateLanguage::Arabic(_) => &ARABIC_WEEKDAYS,
        };
        Some(self.shorten(table.get(weekday)?, abbreviated))
    }

    /// The `am/pm` (`upper`: `AM/PM`) designator; Arabic has no case.
    pub fn meridiem(self, pm: bool, upper: bool) -> &'static str {
        match (self, pm, upper) {
            (DateLanguage::English, false, false) => "am",
            (DateLanguage::English, true, false) => "pm",
            (DateLanguage::English, false, true) => "AM",
            (DateLanguage::English, true, true) => "PM",
            (DateLanguage::Arabic(_), false, _) => "ص",
            (DateLanguage::Arabic(_), true, _) => "م",
        }
    }

    /// English abbreviates to the first three letters; Arabic has no
    /// abbreviated form (see the module docs).
    fn shorten(self, name: &'static str, abbreviated: bool) -> &'static str {
        match self {
            DateLanguage::English if abbreviated => &name[..3],
            _ => name,
        }
    }
}

/// The script class of the letter that decides how text with no
/// `<w:rtl/>` / `<w:cs/>` flag of its own is read.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Arabic,
    Hebrew,
    Other,
}

fn letter_script(c: char) -> Option<Script> {
    c.is_alphabetic().then_some(match c {
        '\u{0600}'..='\u{06FF}'
        | '\u{0750}'..='\u{077F}'
        | '\u{0870}'..='\u{08FF}'
        | '\u{FB50}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFF}' => Script::Arabic,
        '\u{0590}'..='\u{05FF}' | '\u{FB1D}'..='\u{FB4F}' => Script::Hebrew,
        _ => Script::Other,
    })
}

/// The script the text of `range` belongs to: its own first letter, else
/// (a numeric date) the nearest letter before it — the text it was typed
/// into — else the nearest after it. `None`: the paragraph has no letter.
fn script_around(text: &str, range: Range<u32>) -> Option<Script> {
    let (s, e) = (range.start as usize, range.end as usize);
    let own = text.get(s..e).unwrap_or("");
    own.chars()
        .find_map(letter_script)
        .or_else(|| text.get(..s)?.chars().rev().find_map(letter_script))
        .or_else(|| text.get(e..)?.chars().find_map(letter_script))
}

impl StyleCascade<'_> {
    /// Issue #782 — the language `field` of `para` writes its names in
    /// (see the module docs): the `w:lang` of the run its result starts
    /// in, folded `run_defaults → style chain → default character style →
    /// the run` ([`Self::run`], [`Self::text_style`]) and then the theme's
    /// `<w:themeFontLang>`.
    ///
    /// `w:bidi` applies when the run is complex-script — it carries
    /// `<w:rtl/>` / `<w:cs/>`, or (a run the editor authored carries
    /// neither) the result's letters are Arabic / Hebrew, a result without
    /// letters taking the script of the text beside it, and a paragraph
    /// without letters its direction — else `w:val`. Complex-script text
    /// no level gives a `w:bidi` is Arabic (Word's own default complex-
    /// script language is `ar-SA`) unless its letters are Hebrew.
    ///
    /// The table-style layer this cascade may carry is ignored: the
    /// restamp resolves over the document, not over a laid-out cell, and
    /// the screen and the file must not disagree. A field that writes no
    /// names costs nothing.
    pub fn field_language(
        &self,
        run_defaults: &SpanStyle,
        theme_lang: Option<&ThemeFontLang>,
        para: &Paragraph,
        field: &Field,
    ) -> DateLanguage {
        if !matches!(
            field.typed(),
            TypedField::Date { .. } | TypedField::Time { .. }
        ) {
            return DateLanguage::default();
        }
        let cascade = self.in_table_cell(None);
        let own = para
            .spans
            .iter()
            .find(|r| r.start <= field.start && field.start < r.end)
            .map(|r| &r.style);
        let base = cascade.run(run_defaults, para.style_id.as_deref());
        let lang = cascade.text_style(&base, own).lang.unwrap_or_default();
        let script = script_around(&para.text, field.start..field.end);
        let complex = own.is_some_and(SpanStyle::forces_complex_script)
            || match script {
                Some(s) => s != Script::Other,
                None => {
                    para.props
                        .direction
                        .or_else(|| cascade.direction(para.style_id.as_deref()))
                        == Some(TextDirection::Rtl)
                }
            };
        spoken(*lang, theme_lang, complex, script == Some(Script::Hebrew))
    }

    /// Issue #889 — the language of a number written in words in front of
    /// the list item `p`: its paragraph mark's, read as
    /// [`Self::field_language`] reads a result without letters.
    pub fn marker_language(
        &self,
        run_defaults: &SpanStyle,
        theme_lang: Option<&ThemeFontLang>,
        p: &Paragraph,
    ) -> DateLanguage {
        let cascade = self.in_table_cell(None);
        let style = p.style_id.as_deref();
        let own = p.mark_style.as_deref();
        let base = cascade.run(run_defaults, style);
        let lang = cascade.text_style(&base, own).lang.unwrap_or_default();
        let direction = p.props.direction.or_else(|| cascade.direction(style));
        let complex = own.is_some_and(SpanStyle::forces_complex_script)
            || direction == Some(TextDirection::Rtl);
        spoken(*lang, theme_lang, complex, false)
    }
}

/// The language `lang` names for complex-script text or for any other, else
/// the theme's; without one Word's own defaults (`ar-SA`, `en-US`).
fn spoken(
    lang: Lang,
    theme_lang: Option<&ThemeFontLang>,
    complex: bool,
    hebrew: bool,
) -> DateLanguage {
    let tag = match complex {
        true => lang.bidi.or_else(|| theme_lang?.bidi.clone()),
        false => lang.val.or_else(|| theme_lang?.latin.clone()),
    };
    match tag {
        Some(tag) => DateLanguage::for_tag(&tag),
        None if complex && !hebrew => DateLanguage::Arabic(ArabicMonths::Standard),
        None => DateLanguage::English,
    }
}

impl crate::DocumentTree {
    /// Issue #782 — [`StyleCascade::field_language`] of a field of this
    /// document.
    pub fn field_language(&self, para: &Paragraph, field: &Field) -> DateLanguage {
        self.style_cascade().field_language(
            &self.style_run_defaults,
            self.theme.as_deref().map(|t| &t.font_lang),
            para,
            field,
        )
    }

    /// Issue #889 — [`StyleCascade::marker_language`] of an item of this
    /// document.
    pub fn marker_language(&self, p: &Paragraph) -> DateLanguage {
        let theme = self.theme.as_deref().map(|t| &t.font_lang);
        self.style_cascade()
            .marker_language(&self.style_run_defaults, theme, p)
    }

    /// Issue #889 — the language of the document's text: what a paragraph
    /// that says nothing itself speaks. Page numbers and note marks in words
    /// are written in it.
    pub fn text_language(&self) -> DateLanguage {
        self.marker_language(&Paragraph::default())
    }
}

#[cfg(test)]
#[path = "date_language_tests.rs"]
mod tests;
