//! Issue #1154 — the language of text (`<w:lang>`, ECMA-376 Part 1
//! §17.3.2.20). A run names three ([`Lang`]): of its Latin text, of its East
//! Asian text, of its complex-script text. A letter speaks the one of its
//! script; a command names one language, for the letters it is written in.

use text_pipeline::{Script, script_of};

use crate::theme::{FontClass, ThemeFontLang, script_tag_for_lang};
use crate::{Lang, SpanStyle};

/// Which of the three languages of a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LangSlot {
    Latin,
    EastAsian,
    ComplexScript,
}

impl LangSlot {
    pub const ALL: [Self; 3] = [Self::Latin, Self::EastAsian, Self::ComplexScript];

    /// The one `tag` is, by the script it is written in.
    pub fn of_language(tag: &str) -> Self {
        match script_tag_for_lang(tag) {
            Some("Jpan" | "Hang" | "Hans" | "Hant") => Self::EastAsian,
            /* Scripts Word lays out as it does Latin. */
            Some("Viet" | "Geor" | "Armn" | "Cher" | "Cans" | "Ethi" | "Mong" | "Yiii") | None => {
                Self::Latin
            }
            Some(_) => Self::ComplexScript,
        }
    }

    /// The one that speaks for `c`. `None`: `c` says nothing of a language, it
    /// goes with the letters around it: a sign, a digit, and the vowel marks
    /// and the tatweel of an Arabic word.
    pub fn of_letter(c: char) -> Option<Self> {
        if !c.is_alphabetic() {
            return None;
        }
        if text_pipeline::complex_script_tag(c).is_some() {
            Some(Self::ComplexScript)
        } else if FontClass::of(c) == FontClass::EastAsian {
            Some(Self::EastAsian)
        } else {
            (script_of(c) != Script::Common).then_some(Self::Latin)
        }
    }
}

impl Lang {
    /// `tag` as the language of `slot`, the others left as they are.
    pub fn named(slot: LangSlot, tag: &str) -> Self {
        let tag = Some(tag.to_owned());
        match slot {
            LangSlot::Latin => Self {
                val: tag,
                ..Self::default()
            },
            LangSlot::EastAsian => Self {
                east_asia: tag,
                ..Self::default()
            },
            LangSlot::ComplexScript => Self {
                bidi: tag,
                ..Self::default()
            },
        }
    }

    pub fn of(&self, slot: LangSlot) -> Option<&str> {
        match slot {
            LangSlot::Latin => self.val.as_deref(),
            LangSlot::EastAsian => self.east_asia.as_deref(),
            LangSlot::ComplexScript => self.bidi.as_deref(),
        }
    }
}

/// Whether `tag` has the shape of a language tag (BCP 47): `ar`, `en-US`,
/// `zh-Hant-TW`.
pub fn is_language_tag(tag: &str) -> bool {
    let part = |p: &str| (1..=8).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric());
    let mut parts = tag.split('-');
    let first = parts.next().unwrap_or_default();
    first.len() >= 2 && first.bytes().all(|b| b.is_ascii_alphabetic()) && tag.split('-').all(part)
}

impl SpanStyle {
    /// The language of text of this look (all levels folded) in `slot`; one
    /// that nothing names is the theme's, else Word's own default.
    pub fn language(&self, slot: LangSlot, theme: Option<&ThemeFontLang>) -> String {
        let named = self.lang.as_deref().and_then(|l| l.of(slot));
        let theirs = theme.and_then(|t| match slot {
            LangSlot::Latin => t.latin.as_deref(),
            LangSlot::EastAsian => t.east_asia.as_deref(),
            LangSlot::ComplexScript => t.bidi.as_deref(),
        });
        let default = match slot {
            LangSlot::Latin => "en-US",
            LangSlot::EastAsian => "zh-CN",
            LangSlot::ComplexScript => "ar-SA",
        };
        named.or(theirs).unwrap_or(default).to_owned()
    }

    /// [`Self::merged_with`] the formatting `patch` of a command: a language
    /// it names is in the `<w:lang>` a save writes, too.
    pub(crate) fn formatted_with(self, patch: SpanStyle) -> SpanStyle {
        let named = patch.lang.clone().filter(|_| patch.grab_bag.is_none());
        let mut out = self.merged_with(patch);
        if let Some(lang) = named {
            for slot in LangSlot::ALL {
                if let Some(tag) = lang.of(slot) {
                    out.name_language(slot, tag);
                }
            }
        }
        out
    }
}

#[cfg(test)]
#[path = "text_language_tests.rs"]
mod tests;
