//! Issue #415 — the four fonts of a run (`<w:rFonts>`, ECMA-376 Part 1
//! §17.3.2.26): which of them a character is shown in, where a run changes its
//! font, and how they go through the cascade.
//!
//! Word picks the font for every CHARACTER: `ascii` for plain Latin letters,
//! `eastAsia` for Chinese, Japanese and Korean, `hAnsi` for the rest (an
//! accented letter, Greek, a typographic quote, a private-use symbol). The
//! ranges are Word's own ([MS-OI29500], Part 1 Section 17.3.2.26). A run marked
//! as complex script shows its text in `cs`, but one marked right-to-left its
//! numbers in `ascii` ([`numbers`], issue #1288).
//!
//! **`w:hint="eastAsia"`** (issue #1235) moves what several scripts share from
//! `hAnsi` to `eastAsia`: the quotes around Chinese words are as wide as the
//! words. Some accented letters go along in Chinese text alone
//! ([`FontHint::class_of`]). Every range was read off a page Word printed. One
//! thing is left out: in text of another language Word also shows U+0100 to
//! U+02AF ("ā") in a font made for Chinese (SimSun); a font's name does not say
//! so, and here only the language decides.
//!
//! [MS-OI29500]: https://learn.microsoft.com/en-us/openspecs/office_standards/ms-oi29500/aef3c9a6-5d6c-434b-90b7-85e761fd8e62

use std::ops::Range;

use crate::theme::{
    DocumentTheme, FontBinding, FontClass, ResolvedFont, RunFontBindings, ThemeFontRef,
    script_tag_for_lang,
};
use crate::{FontFamily, SpanStyle};

impl FontClass {
    /// The slot `c` is shown in, in a run that is not marked as complex
    /// script ([`SpanStyle::forces_complex_script`]).
    pub fn of(c: char) -> FontClass {
        match u32::from(c) {
            0..=0x7F | 0x0590..=0x07BF | 0xFB1D..=0xFDFF | 0xFE70..=0xFEFE => FontClass::Latin,
            0x1100..=0x11FF
            | 0x2F00..=0x2FDF
            | 0x2FF0..=0x319F
            | 0x3200..=0x4DBF
            | 0x4E00..=0x9FAF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7AF
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFFEF
            | 0x1_0000.. => FontClass::EastAsian,
            _ => FontClass::HighAnsi,
        }
    }
}

/// What a run says about the characters several scripts share (module docs).
#[derive(Clone, Copy)]
pub(crate) enum FontHint {
    None,
    EastAsian {
        /// The run's East Asian text is Chinese.
        chinese: bool,
    },
}

impl FontHint {
    /// The slot `c` is shown in, in a run that is not marked as complex
    /// script.
    pub(crate) fn class_of(self, c: char) -> FontClass {
        let class = FontClass::of(c);
        match self {
            FontHint::EastAsian { chinese }
                if class == FontClass::HighAnsi && is_shared(c, chinese) =>
            {
                FontClass::EastAsian
            }
            _ => class,
        }
    }

    /// The slot of a stretch of text in one font: its first character's that
    /// has a look of its own.
    fn leading(self, text: &str) -> FontClass {
        let first = text.chars().find(|&c| !takes_neighbours_font(c));
        first.map_or(FontClass::Latin, |c| self.class_of(c))
    }
}

/// The characters `w:hint="eastAsia"` moves, `chinese` in Chinese text.
fn is_shared(c: char, chinese: bool) -> bool {
    match u32::from(c) {
        0xA1
        | 0xA4
        | 0xA7..=0xA8
        | 0xAA
        | 0xAD
        | 0xAF..=0xB4
        | 0xB6..=0xBA
        | 0xBC..=0xBF
        | 0xD7
        | 0xF7
        | 0x02B0..=0x03CF
        | 0x0400..=0x04FF
        | 0x2000..=0x27BF
        | 0x2E80..=0x2EFF
        | 0xE000..=0xF8FF
        | 0xFB00..=0xFB1C => true,
        0xE0..=0xE1
        | 0xE8..=0xEA
        | 0xEC..=0xED
        | 0xF2..=0xF3
        | 0xF9..=0xFA
        | 0xFC
        | 0x0100..=0x02AF
        | 0x1E00..=0x1EFF => chinese,
        _ => false,
    }
}

/// `c` draws nothing and has no width (a joiner, a break, the place of an
/// object): it never changes the font.
fn takes_neighbours_font(c: char) -> bool {
    let blank = c.is_whitespace() && !c.is_control() && !matches!(c, '\u{2028}' | '\u{2029}');
    !blank && !text_pipeline::needs_glyph(c)
}

/// The numbers in `text`, a run marked right-to-left, that Word shows in the
/// font of Latin text: digits (0 to 9) and the `,` `.` `:` between two of them.
/// Those behind Latin letters belong to these, and are shown like them.
fn numbers(text: &str, mut each: impl FnMut(Range<usize>)) {
    let digit = |c: char| c.is_ascii_digit();
    let (mut from, mut before, mut behind_latin) = (None, None, false);
    for (at, c) in text.char_indices() {
        let between = |c: char| {
            matches!(c, ',' | '.' | ':')
                && before.is_some_and(digit)
                && text[at + c.len_utf8()..].starts_with(digit)
        };
        if !behind_latin && (digit(c) || between(c)) {
            from.get_or_insert(at);
        } else if let Some(start) = from.take() {
            each(start..at);
        }
        if c.is_alphabetic() {
            behind_latin = !text_pipeline::is_complex_script(c);
        }
        before = Some(c);
    }
    if let Some(start) = from {
        each(start..text.len());
    }
}

/// The theme entry (`<a:font script>`) for East Asian `text` that does not say
/// which language it is in.
fn east_asian_script(text: &str) -> Option<&'static str> {
    text.chars().find_map(|c| match u32::from(c) {
        0x3040..=0x30FF | 0x31F0..=0x31FF | 0xFF66..=0xFF9F => Some("Jpan"),
        0x1100..=0x11FF | 0x3130..=0x318F | 0xAC00..=0xD7AF => Some("Hang"),
        0x3100..=0x312F | 0x31A0..=0x31BF => Some("Hant"),
        _ => None,
    })
}

impl SpanStyle {
    /// The Latin family this level names for itself (`w:ascii`, else
    /// `w:hAnsi`), modeled or raw: what [`FontBinding::Name`] stands for.
    pub(crate) fn own_family(&self) -> Option<FontFamily> {
        own_family(&self.font_family, &self.raw_font_family)
    }

    /// Issue #355 — the family this (cascade-merged) style lays out text of
    /// `class` in: the slot's theme binding resolved through `theme` (with
    /// `script_hint` choosing the supplemental script entry, see
    /// [`DocumentTheme::theme_font`]) — else the family the slot names — else
    /// `None`, which leaves the choice to the font stack's per-script
    /// fallback. A theme reference that does not resolve (no theme part,
    /// an empty typeface, an unknown value) falls through to the explicit
    /// name, which is how a producer that writes both caches the
    /// resolved face.
    ///
    /// Complex-script text has its own name slot (issue #249,
    /// `font_family_cs`) and never borrows the Latin one, as in Word: an unset
    /// `w:cs` leaves Arabic text on the font stack's per-script face. East
    /// Asian text whose slot leads nowhere is shown like the text around it.
    pub fn resolve_font(
        &self,
        theme: Option<&DocumentTheme>,
        class: FontClass,
        script_hint: Option<&str>,
    ) -> Option<ResolvedFont> {
        let named = |family| ResolvedFont {
            family,
            from_theme: false,
        };
        let binding = self.font_bindings.as_deref().and_then(|b| match class {
            FontClass::Latin => b.ascii.as_ref().or(b.h_ansi.as_ref()),
            FontClass::HighAnsi => b.h_ansi.as_ref().or(b.ascii.as_ref()),
            FontClass::EastAsian => b.east_asia.as_ref(),
            FontClass::ComplexScript => b.cs.as_ref(),
        });
        let bound = match binding {
            Some(FontBinding::Theme(value)) => ThemeFontRef::parse(value)
                .and_then(|r| theme?.theme_font(r, script_hint))
                .and_then(FontFamily::from_display_name)
                .map(|family| ResolvedFont {
                    family,
                    from_theme: true,
                }),
            Some(FontBinding::Named(family)) => Some(named(family.clone())),
            Some(FontBinding::Name) | None => None,
        };
        let latin = |class| self.resolve_font(theme, class, None);
        match class {
            FontClass::ComplexScript => bound.or_else(|| self.font_family_cs.clone().map(named)),
            FontClass::Latin | FontClass::HighAnsi => {
                bound.or_else(|| self.own_family().map(named))
            }
            FontClass::EastAsian => {
                let own = || self.own_family().map(named);
                let of_the_slot = bound.or_else(|| match binding {
                    Some(FontBinding::Name) => own(),
                    _ => None,
                });
                let h_ansi = latin(FontClass::HighAnsi);
                match of_the_slot {
                    Some(f) if !is_not_east_asian(&f.family) => Some(f),
                    Some(f) if h_ansi != latin(FontClass::Latin) => Some(f),
                    _ => h_ansi,
                }
            }
        }
    }

    /// The font of `text`, a stretch of a run in this (cascade-merged) style
    /// that shows one: the empty text's is the paragraph mark's.
    pub fn font_of(&self, theme: Option<&DocumentTheme>, text: &str) -> Option<FontFamily> {
        let (class, script) = match self.forces_complex_script() {
            true => {
                let tag = text.chars().find_map(text_pipeline::complex_script_tag);
                (FontClass::ComplexScript, tag.or(Some("Arab")))
            }
            false => (self.font_hint().leading(text), self.east_asian_script(text)),
        };
        self.resolve_font(theme, class, script).map(|f| f.family)
    }

    /// [`Self::font_stretches`] of a run marked as complex script.
    fn marked_stretches(
        &self,
        theme: Option<&DocumentTheme>,
        text: &str,
        each: &mut dyn FnMut(Range<usize>, Option<&FontFamily>),
    ) {
        let marked = self.font_of(theme, text);
        let mut done = 0;
        if self.rtl == Some(true) && text.contains(|c: char| c.is_ascii_digit()) {
            let latin = self.resolve_font(theme, FontClass::Latin, None);
            let latin = latin.map(|f| f.family);
            /* Without a font in either the two show different defaults. */
            if latin != marked || marked.is_none() {
                numbers(text, |number| {
                    if number.start > done {
                        each(done..number.start, marked.as_ref());
                    }
                    done = number.end;
                    each(number, latin.as_ref());
                });
            }
        }
        if done < text.len() || text.is_empty() {
            each(done..text.len(), marked.as_ref());
        }
    }

    /// Where `text`, one run in this (cascade-merged) style, changes its
    /// font: `each` gets the stretches in order, with the font of each. One
    /// for a run that shows a single font, whatever it holds. A character and
    /// its marks are never parted, and what draws nothing goes with the text
    /// in front of it.
    pub fn font_stretches(
        &self,
        theme: Option<&DocumentTheme>,
        text: &str,
        each: &mut dyn FnMut(Range<usize>, Option<&FontFamily>),
    ) {
        if self.forces_complex_script() {
            return self.marked_stretches(theme, text, each);
        }
        if !self.may_change_font_in(text) {
            return each(0..text.len(), self.font_of(theme, text).as_ref());
        }
        let (hint, script) = (self.font_hint(), self.east_asian_script(text));
        let font = |class| self.resolve_font(theme, class, script).map(|f| f.family);
        let ascii = font(FontClass::Latin);
        let h_ansi = font(FontClass::HighAnsi);
        let east_asia = font(FontClass::EastAsian);
        let mut start = 0;
        let mut current: Option<&Option<FontFamily>> = None;
        let mut from = 0;
        for to in text_pipeline::grapheme_boundaries(text).skip(1) {
            let at = std::mem::replace(&mut from, to);
            let cluster = &text[at..to];
            if cluster.chars().all(takes_neighbours_font) {
                continue;
            }
            let shown = match hint.leading(cluster) {
                FontClass::EastAsian => &east_asia,
                FontClass::HighAnsi => &h_ansi,
                FontClass::Latin | FontClass::ComplexScript => &ascii,
            };
            if let Some(before) = current.filter(|before| *before != shown) {
                each(start..at, before.as_ref());
                start = at;
            }
            current = Some(shown);
        }
        each(start..text.len(), current.unwrap_or(&ascii).as_ref());
    }

    /// The theme entry for East Asian `text` in this style: that of its
    /// language, else of its letters.
    fn east_asian_script(&self, text: &str) -> Option<&'static str> {
        let lang = self.lang.as_deref().and_then(|l| l.east_asia.as_deref());
        lang.and_then(script_tag_for_lang)
            .or_else(|| east_asian_script(text))
    }

    pub(crate) fn font_hint(&self) -> FontHint {
        if !self.hints_east_asia() {
            return FontHint::None;
        }
        let lang = self.lang.as_deref().and_then(|l| l.east_asia.as_deref());
        let script = lang.and_then(script_tag_for_lang);
        FontHint::EastAsian {
            chinese: matches!(script, Some("Hans" | "Hant")),
        }
    }

    /// Issue #1235 — the text says `w:hint="eastAsia"`.
    pub fn hints_east_asia(&self) -> bool {
        let slots = self.font_bindings.as_deref();
        slots.is_some_and(|b| b.hints_east_asia)
    }

    /// The font that hint leads to in `text`; `None` without one.
    pub fn hinted_font(&self, theme: Option<&DocumentTheme>, text: &str) -> Option<FontFamily> {
        let script = self.east_asian_script(text);
        let font = || self.resolve_font(theme, FontClass::EastAsian, script);
        self.hints_east_asia().then(font)?.map(|f| f.family)
    }

    /// This style without the hint of [`Self::hints_east_asia`].
    pub fn without_east_asian_hint(mut self) -> SpanStyle {
        if let Some(slots) = self.font_bindings.as_deref_mut() {
            slots.hints_east_asia = false;
        }
        self.font_bindings.take_if(|slots| slots.is_empty());
        self
    }

    /// This formatting patch, its font being that of East Asian text too:
    /// a font named alone is not ([`merge`]).
    pub fn with_east_asian_font(mut self) -> SpanStyle {
        if self.names_latin_family() {
            let name = Some(FontBinding::Name);
            self.font_bindings = Some(Box::new(RunFontBindings {
                ascii: name.clone(),
                h_ansi: name.clone(),
                cs: name.clone().filter(|_| self.font_family_cs.is_some()),
                east_asia: name,
                ..Default::default()
            }));
        }
        self
    }

    /// A cheap look in front of the exact one: whether `text` holds
    /// characters of two slots that do not say the same.
    fn may_change_font_in(&self, text: &str) -> bool {
        let Some(b) = self.font_bindings.as_deref() else {
            return false;
        };
        let latin_alike = b.ascii == b.h_ansi || b.ascii.is_none() || b.h_ansi.is_none();
        if text.is_ascii() || (latin_alike && b.east_asia.is_none()) {
            return false;
        }
        let hint = self.font_hint();
        let (mut ascii, mut h_ansi, mut east_asia) = (false, false, false);
        for c in text.chars() {
            let seen = match hint.class_of(c) {
                FontClass::EastAsian => &mut east_asia,
                FontClass::HighAnsi => &mut h_ansi,
                FontClass::Latin | FontClass::ComplexScript => &mut ascii,
            };
            *seen = *seen || !takes_neighbours_font(c);
        }
        (ascii && h_ansi && !latin_alike) || (east_asia && (ascii || h_ansi))
    }
}

/// The one family East Asian text is not shown in although its slot names it,
/// as long as the two Latin slots agree: it then takes theirs.
fn is_not_east_asian(family: &FontFamily) -> bool {
    family
        .display_name()
        .trim()
        .eq_ignore_ascii_case("Times New Roman")
}

fn own_family(family: &Option<FontFamily>, raw: &Option<String>) -> Option<FontFamily> {
    family
        .clone()
        .or_else(|| raw.as_deref().and_then(FontFamily::from_display_name))
}

/// The fonts of one formatting level as the cascade folds them: the Latin
/// family it names (modeled or raw, ONE name, issue #424) and what its slots
/// say.
pub(crate) struct LevelFonts {
    pub family: Option<FontFamily>,
    pub raw: Option<String>,
    pub bindings: Option<Box<RunFontBindings>>,
}

/// Issues #355 / #415 — the fonts of `patch` over those of `base`, applied by
/// [`SpanStyle::merged_with`] at every level (docDefaults → style chain →
/// paragraph mark → character style → direct formatting → engine edits).
///
/// A level that mentions a slot replaces it whole, name or theme — Word's own
/// behaviour: picking Arial for text in a theme-fonted document writes
/// `w:ascii="Arial"` and the text shows Arial, although the inherited
/// `w:asciiTheme` was never removed. A slot it does not mention keeps what it
/// showed, also when the family below it changes: `w:ascii` alone leaves an
/// accented letter in the font it had ([`FontBinding::Named`]).
///
/// A patch that names a family and no slot for it (the toolbar, `ModifyStyle`,
/// HTML paste) means the slots its writer spells: `ascii` and `hAnsi`, and with
/// `names_cs` (a complex-script family, issue #249) `cs`; never `eastAsia`.
pub(crate) fn merge(base: LevelFonts, patch: LevelFonts, names_cs: bool) -> LevelFonts {
    let here_own = own_family(&patch.family, &patch.raw);
    let bare = patch.bindings.is_none();
    if here_own.is_none() && bare && !names_cs {
        return LevelFonts {
            family: patch.family.or(base.family),
            raw: patch.raw.or(base.raw),
            bindings: base.bindings,
        };
    }
    let below_own = own_family(&base.family, &base.raw);
    let below = base.bindings.map(|b| *b).unwrap_or_default();
    let here = patch.bindings.map(|b| *b).unwrap_or_default();
    let speaks_latin = here.ascii.is_some() || here.h_ansi.is_some();
    /* The Latin pair said by the family alone. */
    let whole = |own: &Option<FontFamily>, b: &RunFontBindings| {
        own.is_some() && b.ascii.is_none() && b.h_ansi.is_none()
    };
    let whole_below = whole(&below_own, &below);
    /* `font_family` is the family of `ascii` where that has a name. */
    let ascii_named_below =
        whole_below || matches!(below.ascii, Some(FontBinding::Name | FontBinding::Named(_)));
    let takes_own =
        here_own.is_some() && !(here.ascii.is_none() && here.h_ansi.is_some() && ascii_named_below);
    let own = match takes_own {
        true => &here_own,
        false => &below_own,
    };
    /* What a slot said beside `beside`, said beside `own`. */
    let moved = |slot: Option<FontBinding>, beside: &Option<FontFamily>| match (slot, beside) {
        (Some(FontBinding::Name), Some(f)) if beside != own => Some(FontBinding::Named(f.clone())),
        (Some(FontBinding::Named(f)), _) if Some(&f) == own.as_ref() => Some(FontBinding::Name),
        (slot, _) => slot,
    };
    let latin = |here_slot: Option<FontBinding>, below_slot: Option<FontBinding>| {
        if whole(&here_own, &here) {
            let bound = below.ascii.is_some() || below.h_ansi.is_some();
            return bound.then_some(FontBinding::Name);
        }
        let implied = (whole_below && speaks_latin).then_some(FontBinding::Name);
        moved(here_slot, &here_own).or_else(|| moved(below_slot.or(implied), &below_own))
    };
    let bindings = RunFontBindings {
        ascii: latin(here.ascii.clone(), below.ascii.clone()),
        h_ansi: latin(here.h_ansi.clone(), below.h_ansi.clone()),
        east_asia: moved(here.east_asia.clone(), &here_own)
            .or_else(|| moved(below.east_asia.clone(), &below_own)),
        cs: here.cs.clone().or(match below.cs.clone() {
            Some(FontBinding::Theme(_)) if bare && names_cs => Some(FontBinding::Name),
            slot => slot,
        }),
        hints_east_asia: here.hints_east_asia || below.hints_east_asia,
    };
    let (family, raw) = match (takes_own, here_own.is_some()) {
        (true, _) => (patch.family, patch.raw),
        (false, true) => (base.family, base.raw),
        (false, false) => (base.family, patch.raw.or(base.raw)),
    };
    LevelFonts {
        family,
        raw,
        bindings: (!bindings.is_empty()).then(|| Box::new(bindings)),
    }
}

#[cfg(test)]
#[path = "font_slots_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "font_hint_tests.rs"]
mod hint_tests;
