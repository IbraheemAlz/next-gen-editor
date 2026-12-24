//! Issue #1154 — the language list of the status bar: which language a command
//! gives to text, and which one the caret's text is in ([`engine::LangSlot`]).
//! Issue #1362 — and which one a voice reads the text in.

use engine::{
    DocumentTheme, DocumentTree, Lang, LangSlot, Paragraph, RangeTarget, SpanStyle, TypingFormat,
    is_language_tag,
};

/// What the patch of a command says for the language `tag`: it is one of the
/// letters it is written in. What is no language tag says nothing.
pub(crate) fn named(tag: &str) -> Option<Box<Lang>> {
    is_language_tag(tag).then(|| Box::new(Lang::named(LangSlot::of_language(tag), tag)))
}

/// The first language `patch` names.
fn slot_named(patch: &SpanStyle) -> Option<LangSlot> {
    let lang = patch.lang.as_deref()?;
    LangSlot::ALL.into_iter().find(|&s| lang.of(s).is_some())
}

/// Which one the text typed next was given.
pub(crate) fn armed(format: &TypingFormat) -> Option<LangSlot> {
    slot_named(&format.patch)
}

/// The language `patch` names, for the text of `targets`: text without one
/// letter of its script is in it all the same (Arabic chosen for a word in
/// Latin letters); beside such letters the others keep theirs.
pub(crate) fn for_text(doc: &DocumentTree, targets: &[RangeTarget], patch: &mut SpanStyle) {
    let Some(named) = slot_named(patch) else {
        return;
    };
    let mut spoken = Vec::new();
    for t in targets {
        let p = doc.paragraph_at_path(&t.path);
        let text = p.and_then(|p| p.text.get(t.lo as usize..t.hi as usize));
        for slot in text
            .unwrap_or_default()
            .chars()
            .filter_map(LangSlot::of_letter)
        {
            if slot == named {
                return;
            }
            if !spoken.contains(&slot) {
                spoken.push(slot);
            }
        }
    }
    let tag = patch.lang.as_deref().and_then(|l| l.of(named));
    let Some(tag) = tag.map(str::to_owned) else {
        return;
    };
    for slot in spoken {
        let own = Some(Box::new(Lang::named(slot, &tag)));
        patch.lang = Lang::merged_with(patch.lang.take(), own);
    }
}

/// Which language speaks for the text at `offset`: that of the nearest letter,
/// before a caret and from the start of a selection. Bounded, as
/// `caret_script_tag`.
pub(crate) fn slot_at(para: &Paragraph, offset: u32, caret: bool) -> Option<LangSlot> {
    let text = para.text.as_str();
    let (before, after) = text.split_at(para.snap_offset(offset) as usize);
    let mut back = before.chars().rev().take(crate::SCRIPT_TAG_SCAN);
    let mut on = after.chars().take(crate::SCRIPT_TAG_SCAN);
    if caret {
        back.chain(on).find_map(LangSlot::of_letter)
    } else {
        on.find_map(LangSlot::of_letter)
            .or_else(|| back.find_map(LangSlot::of_letter))
    }
}

/// Issue #1362 — the languages of `text` in this look that its letters do not
/// tell a voice: French for Latin letters, Persian for Arabic ones. English and
/// Arabic are what it takes them for anyway. A language written in letters of
/// another kind is left out: many a file calls its Arabic text English.
pub(crate) fn beyond_letters(
    look: &SpanStyle,
    theme: Option<&DocumentTheme>,
    text: &str,
) -> Vec<String> {
    let theme = theme.map(|t| &t.font_lang);
    let named = |slot: LangSlot| {
        /* Windows names an order of sorting behind the language: `es-ES_tradnl`. */
        let tag = look.language(slot, theme).split('_').next()?;
        let told = match slot {
            LangSlot::Latin => is_a(tag, "en"),
            LangSlot::ComplexScript => is_a(tag, "ar"),
            LangSlot::EastAsian => tag == "zh-CN",
        };
        let own = !told && is_language_tag(tag) && LangSlot::of_language(tag) == slot;
        (own && has_letters(text, Some(slot))).then(|| tag.to_owned())
    };
    LangSlot::ALL.into_iter().filter_map(named).collect()
}

/// Whether `text` with these languages is read on in the voice of the text in
/// front of it: in the same ones, or there is no letter in it.
pub(crate) fn same_voice(before: &[String], languages: &[String], text: &str) -> bool {
    before == languages || !has_letters(text, None)
}

/// Whether `tag` is a kind of `language`: `en-GB` of `en`.
fn is_a(tag: &str, language: &str) -> bool {
    let first = tag.split('-').next().unwrap_or_default();
    first.eq_ignore_ascii_case(language)
}

/// Whether a letter of `slot` (`None`: of any) is in `text`.
fn has_letters(text: &str, slot: Option<LangSlot>) -> bool {
    let mut spoken = text.chars().filter_map(LangSlot::of_letter);
    spoken.any(|s| slot.is_none_or(|slot| s == slot))
}

#[cfg(test)]
#[path = "text_language_tests.rs"]
mod tests;
