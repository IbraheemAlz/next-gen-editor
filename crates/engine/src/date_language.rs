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
//! **Languages.** Arabic (every `ar-*` region), English and the languages of
//! `date_names.txt` (issue #828); any other writes the English names.
//!
//! **Data.** The names are those of Unicode CLDR 48
//! (`cldr-dates-full/main/<locale>/ca-gregorian.json`; Unicode License V3,
//! see `THIRD-PARTY-NOTICES.md`). CLDR gives the Arabic locales five
//! month sets ([`ArabicMonths`]), one weekday set and one pair of
//! designators, and no shorter `abbreviated` form: `MMM` / `ddd` write the
//! whole name (cutting an Arabic name after three letters, the English
//! rule, would not be a word). Word takes its names from Windows, whose
//! short forms may differ in a full stop.
//!
//! **Digits** are always written as ASCII `0`-`9`. Which digit SHAPES an
//! Arabic document shows is a setting of the application that displays it
//! (Word: `Options.ArabicNumeral`, "Arabic" / "Hindi" / "Context"), never
//! something the stored text carries.

use std::ops::Range;
use std::sync::LazyLock;

use crate::{
    BlockPath, Field, Lang, Paragraph, SpanStyle, StyleCascade, TextDirection, ThemeFontLang,
    TypedField, visit_rendered_paragraphs,
};

/// The language of a DATE / TIME field's names (see the module docs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DateLanguage {
    /// English — also the fallback for a language with no table here.
    #[default]
    English,
    Arabic(ArabicMonths),
    Named(NamedLanguage),
}

/// A language of `date_names.txt`, by its place there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NamedLanguage(u8);

/// How a month is named.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MonthForm {
    /// Beside its day: `24 grudnia 2026`.
    WithDay,
    /// Without one: `grudzień 2026`.
    Alone,
    /// `MMM`.
    Short,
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

/// The months of the Hijri year in English, as the examples of ECMA-376
/// §17.16.5.13 spell the last two; the others are not documented.
const HIJRI_ENGLISH: [&str; 12] = [
    "Muharram",
    "Safar",
    "Rabi' I",
    "Rabi' II",
    "Jumada I",
    "Jumada II",
    "Rajab",
    "Sha'ban",
    "Ramadan",
    "Shawwal",
    "Thoul Ki'dah",
    "Thoul Hijjah",
];

/// CLDR 48, every Arabic locale (`ca-islamic.json`).
const HIJRI_ARABIC: [&str; 12] = [
    "محرم",
    "صفر",
    "ربيع الأول",
    "ربيع الآخر",
    "جمادى الأولى",
    "جمادى الآخرة",
    "رجب",
    "شعبان",
    "رمضان",
    "شوال",
    "ذو القعدة",
    "ذو الحجة",
];

/// One language of `date_names.txt`, which says what its lines are.
struct Names {
    tag: &'static str,
    months: [&'static str; 12],
    alone: [&'static str; 12],
    short: [&'static str; 12],
    days: [&'static str; 7],
    short_days: [&'static str; 7],
    /// Before and after noon; `None` where that is AM and PM.
    clock: Option<[&'static str; 2]>,
    hijri: [&'static str; 12],
}

static NAMES: LazyLock<Vec<Names>> = LazyLock::new(|| {
    include_str!("date_names.txt")
        .split("\n@")
        .skip(1)
        .map(Names::read)
        .collect()
});

impl Names {
    fn read(entry: &'static str) -> Names {
        /// The names behind `key`; a line that is not there is `None`.
        fn list<const N: usize>(entry: &'static str, key: &str) -> Option<[&'static str; N]> {
            let line = entry
                .lines()
                .find_map(|l| l.strip_prefix(key)?.strip_prefix(' '))?;
            let mut names = [""; N];
            for (slot, name) in names.iter_mut().zip(line.split(',')) {
                *slot = name;
            }
            Some(names)
        }
        let months = list(entry, "months").unwrap_or(ENGLISH_MONTHS);
        let days = list(entry, "days").unwrap_or(ENGLISH_WEEKDAYS);
        Names {
            tag: entry.lines().next().unwrap_or_default(),
            months,
            alone: list(entry, "alone").unwrap_or(months),
            short: list(entry, "short").unwrap_or(months),
            days,
            short_days: list(entry, "short-days").unwrap_or(days),
            clock: list(entry, "clock"),
            hijri: list(entry, "hijri").unwrap_or(HIJRI_ENGLISH),
        }
    }
}

impl NamedLanguage {
    fn names(self) -> &'static Names {
        &NAMES[usize::from(self.0)]
    }
}

impl DateLanguage {
    /// The language a BCP 47 `tag` (`ar-SA`, `en-US`, a bare `ar`) writes
    /// date names in. A language without a table falls back to English.
    pub fn for_tag(tag: &str) -> DateLanguage {
        let mut parts = tag.trim().split(['-', '_']);
        let language = parts.next().unwrap_or_default();
        if !language.eq_ignore_ascii_case("ar") {
            return NAMES
                .iter()
                .position(|n| n.tag.eq_ignore_ascii_case(language))
                .and_then(|i| u8::try_from(i).ok())
                .map_or(DateLanguage::English, |i| {
                    DateLanguage::Named(NamedLanguage(i))
                });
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
            DateLanguage::Named(l) => l.names().tag,
        }
    }

    pub fn is_right_to_left(self) -> bool {
        matches!(self.tag(), "ar" | "fa" | "he" | "ur")
    }

    /// The name of the Gregorian `month` (1-based); `None` for a month
    /// outside `1..=12`.
    pub fn month_name(self, month: u32, form: MonthForm) -> Option<&'static str> {
        let table = match self {
            DateLanguage::English => &ENGLISH_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Standard) => &ARABIC_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Levant) => &LEVANT_MONTHS,
            DateLanguage::Arabic(ArabicMonths::AlgeriaTunisia) => &ALGERIA_TUNISIA_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Morocco) => &MOROCCO_MONTHS,
            DateLanguage::Arabic(ArabicMonths::Mauritania) => &MAURITANIA_MONTHS,
            DateLanguage::Named(l) => match form {
                MonthForm::WithDay => &l.names().months,
                MonthForm::Alone => &l.names().alone,
                MonthForm::Short => &l.names().short,
            },
        };
        Some(self.shorten(nth(table, month)?, form == MonthForm::Short))
    }

    /// The name of `month` of the Hijri year. No short form is known.
    pub fn hijri_month_name(self, month: u32) -> Option<&'static str> {
        nth(
            match self {
                DateLanguage::English => &HIJRI_ENGLISH,
                DateLanguage::Arabic(_) => &HIJRI_ARABIC,
                DateLanguage::Named(l) => &l.names().hijri,
            },
            month,
        )
    }

    /// The name of `weekday` (`0` = Sunday), abbreviated for `ddd`.
    pub fn weekday_name(self, weekday: usize, abbreviated: bool) -> Option<&'static str> {
        let table = match self {
            DateLanguage::English => &ENGLISH_WEEKDAYS,
            DateLanguage::Arabic(_) => &ARABIC_WEEKDAYS,
            DateLanguage::Named(l) if abbreviated => &l.names().short_days,
            DateLanguage::Named(l) => &l.names().days,
        };
        Some(self.shorten(table.get(weekday)?, abbreviated))
    }

    /// The `am/pm` (`upper`: `AM/PM`) designator, in that case where it is
    /// these letters.
    pub fn meridiem(self, pm: bool, upper: bool) -> &'static str {
        let own = match self {
            DateLanguage::English => None,
            DateLanguage::Arabic(_) => Some(["ص", "م"]),
            DateLanguage::Named(l) => l.names().clock,
        };
        match (own, pm, upper) {
            (Some([am, _]), false, _) => am,
            (Some([_, pm]), true, _) => pm,
            (None, false, false) => "am",
            (None, true, false) => "pm",
            (None, false, true) => "AM",
            (None, true, true) => "PM",
        }
    }

    /// English abbreviates to the first three letters; Arabic has no
    /// abbreviated form (see the module docs), the others a table of them.
    fn shorten(self, name: &'static str, abbreviated: bool) -> &'static str {
        match self {
            DateLanguage::English if abbreviated => &name[..3],
            _ => name,
        }
    }
}

/// The month of this number (1-based).
pub(crate) fn nth(table: &[&'static str; 12], month: u32) -> Option<&'static str> {
    table
        .get(usize::try_from(month.checked_sub(1)?).ok()?)
        .copied()
}

/// The script class of the letter that decides how text with no
/// `<w:rtl/>` / `<w:cs/>` flag of its own is read. Every one but `Other` is
/// a complex script.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Script {
    Arabic,
    Hebrew,
    Devanagari,
    Thai,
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
        '\u{0900}'..='\u{097F}' => Script::Devanagari,
        '\u{0E00}'..='\u{0E7F}' => Script::Thai,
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
    /// `w:bidi` applies when the run is complex-script: it or its
    /// paragraph style says `<w:rtl/>` / `<w:cs/>`, or (a file may mark
    /// nothing) the result's letters are Arabic, Hebrew, Hindi or Thai, a
    /// result without letters taking the script of the text beside it, and a
    /// paragraph without letters its direction — else `w:val`. Complex-script
    /// text no level gives a `w:bidi` is Arabic (Word's own default complex-
    /// script language is `ar-SA`) unless its letters are not.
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
        let style = cascade.text_style(&base, own);
        let script = script_around(&para.text, field.start..field.end);
        let complex = style.forces_complex_script()
            || match script {
                Some(s) => s != Script::Other,
                None => {
                    para.props
                        .direction
                        .or_else(|| cascade.direction(para.style_id.as_deref()))
                        == Some(TextDirection::Rtl)
                }
            };
        let lang = style.lang.unwrap_or_default();
        spoken(*lang, theme_lang, complex, script)
    }

    /// Issue #889 — the language of a number written in words in front of
    /// the list item `p`: its paragraph mark's, read as
    /// [`Self::field_language`] reads a result with these `letters`.
    fn marker_language(
        &self,
        run_defaults: &SpanStyle,
        theme_lang: Option<&ThemeFontLang>,
        p: &Paragraph,
        letters: Option<Script>,
    ) -> DateLanguage {
        let cascade = self.in_table_cell(None);
        let style_id = p.style_id.as_deref();
        let base = cascade.run(run_defaults, style_id);
        let mark = cascade.text_style(&base, p.mark_style.as_deref());
        let direction = p.props.direction.or_else(|| cascade.direction(style_id));
        let complex = mark.forces_complex_script() || direction == Some(TextDirection::Rtl);
        let lang = mark.lang.unwrap_or_default();
        spoken(*lang, theme_lang, complex, letters)
    }
}

/// The language `lang` names for complex-script text or for any other, else
/// the theme's; without one Word's own defaults (`ar-SA`, `en-US`). Arabic is
/// the default of every complex script, so it is not believed of `letters`
/// that are none of its.
fn spoken(
    lang: Lang,
    theme_lang: Option<&ThemeFontLang>,
    complex: bool,
    letters: Option<Script>,
) -> DateLanguage {
    if !complex {
        return lang
            .val
            .or_else(|| theme_lang?.latin.clone())
            .map_or(DateLanguage::English, |tag| DateLanguage::for_tag(&tag));
    }
    let named = lang
        .bidi
        .or_else(|| theme_lang?.bidi.clone())
        .map_or(DateLanguage::Arabic(ArabicMonths::Standard), |tag| {
            DateLanguage::for_tag(&tag)
        });
    match (named, letters) {
        (DateLanguage::Arabic(_), Some(Script::Hebrew)) => DateLanguage::for_tag("he"),
        (DateLanguage::Arabic(_), Some(Script::Devanagari)) => DateLanguage::for_tag("hi"),
        (DateLanguage::Arabic(_), Some(Script::Thai)) => DateLanguage::for_tag("th"),
        _ => named,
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
        self.marker_language_with(p, None)
    }

    fn marker_language_with(&self, p: &Paragraph, letters: Option<Script>) -> DateLanguage {
        let theme = self.theme.as_deref().map(|t| &t.font_lang);
        self.style_cascade()
            .marker_language(&self.style_run_defaults, theme, p, letters)
    }

    /// Do the numbers of a list that begins with the paragraph at `path` belong
    /// to Arabic text? It runs from the right, and neither its letters nor its
    /// language are another's: Hebrew counts `1.`, Persian has digits of its
    /// own. Without a letter it goes on as the text in front of it.
    pub(crate) fn counts_in_arabic(&self, path: &BlockPath) -> bool {
        let Some(p) = self.paragraph_at_path(path) else {
            return false;
        };
        let of_its_style = || self.style_cascade().direction(p.style_id.as_deref());
        if p.props.direction.or_else(of_its_style) != Some(TextDirection::Rtl) {
            return false;
        }
        let from_the_right = |p: &Paragraph| {
            let mut letters = p.text.chars().filter_map(letter_script);
            letters.find(|s| matches!(s, Script::Arabic | Script::Hebrew))
        };
        let letters = from_the_right(p).or_else(|| {
            let (mut last, mut there) = (None, false);
            visit_rendered_paragraphs(self.blocks.iter(), &mut Vec::new(), 0, &mut |at, p| {
                there |= at == path.steps.as_slice();
                if !there {
                    last = from_the_right(p).or(last);
                }
            });
            last
        });
        self.marker_language_with(p, letters).tag() == "ar"
    }

    /// Issue #889 — the language of the document's text: what a paragraph
    /// that says nothing itself speaks. Page numbers and note marks in words
    /// are written in it.
    pub fn text_language(&self) -> DateLanguage {
        self.marker_language(&Paragraph::default())
    }
}

#[cfg(test)]
#[path = "date_names_tests.rs"]
mod names_tests;
#[cfg(test)]
#[path = "date_language_tests.rs"]
mod tests;
