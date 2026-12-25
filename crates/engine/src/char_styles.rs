//! Issue #801 — the document's CHARACTER styles (`<w:style
//! w:type="character">`: `Emphasis`, `Strong`, `Quote Char`, an author's
//! own), the run half of Word's style gallery.
//!
//! **A run names its style, it never holds it.** [`SpanStyle::char_style`]
//! is the `<w:rStyle>` id; the span beside it is the run's DIRECT formatting
//! only. What the style gives the text comes from
//! [`DocumentTree::char_styles`] at every read, through the ONE text fold
//! ([`crate::StyleCascade::text_style`]: `docDefaults → table style →
//! paragraph style chain → character style chain → the run`), so an edited
//! definition restyles its runs, a regenerated run writes `<w:rStyle>` and
//! no copy of the style, and clearing the style gives the paragraph's look
//! back. (The readers used to fold the chain into the span.)
//!
//! - A run naming no character style takes the document's DEFAULT one
//!   ([`DocumentTree::default_char_style`]).
//! - A run naming one the document does not define takes none (Word), its
//!   span as is — a snapshot older than this table, whose spans still hold
//!   the style's properties, keeps its look.
//! - **Toggle properties** (ECMA-376 §17.7.3 — bold, italic, strike, caps,
//!   small caps, hidden, the complex-script twins): the character level does not
//!   override the paragraph level, it TOGGLES it. `Strong` in a bold heading
//!   and `Emphasis` in an italic quotation come out upright, as in Word; an
//!   explicit OFF in a style leaves the paragraph's value; a property the
//!   document defaults turn on stays on; the run's own formatting is
//!   absolute. The paragraph level toggles a table style's the same way
//!   (issue #913, [`crate::StyleCascade::run`]); one level's `basedOn` chain
//!   does not toggle itself.
//!
//! **Built-in styles** ([`builtin_character_style`]). Word knows `Emphasis`,
//! `Strong`, `Subtle Reference`, … whether or not `styles.xml` defines them.
//! Like the paragraph ones ([`crate::builtin_styles`], issue #785) a style
//! the table lacks is copied into it when it is first USED
//! ([`DocumentTree::with_char_style_for`]) and written with the save; a
//! document nobody applies one in keeps its bytes. The definitions are Word
//! 365's, without the theme bindings (an engine-authored document has no
//! theme): the accent is `#0F4761`, like the built-in headings.
//!
//! **Linked styles** (`<w:link>`). A paragraph style and a character style
//! naming each other are the two halves of one style: applied to part of a
//! paragraph the paragraph style acts through its character half
//! ([`DocumentTree::with_character_half`]), and editing one half edits the
//! run formatting of the other. A style list shows the paragraph half only.

use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

use crate::builtin_styles::{ACCENT, GREY_QUOTE, GREY_REFERENCE, settle};
use crate::link_style::LINK_COLOR;
use crate::style_gallery::{StyleGallery, builtin_character_gallery, style_display_name};
use crate::theme::ThemeColorRef;
use crate::{
    DocumentTree, LetterLook, MAX_STYLE_CHAIN, Paragraph, RangeTarget, SpanStyle, UnderlineStyle,
    VertAlign, for_each_paragraph_nested,
};

/// One `<w:style w:type="character">` (module docs).
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub struct CharacterStyle {
    /// `w:styleId` — what `<w:rStyle w:val>` references (`Emphasis`).
    pub id: String,
    /// `<w:name w:val>` as read (issue #297's rule: never the id). Empty
    /// when the source has none.
    pub name: String,
    /// `<w:basedOn w:val>` — the parent character style.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub based_on: Option<String>,
    /// The style's OWN `<w:rPr>` (not its chain's).
    pub run: SpanStyle,
    /// `<w:link w:val>` — the paragraph style this is the character half of.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// `w:default="1"` (`DefaultParagraphFont`): the style of every run that
    /// names none. Never offered, never written on a run.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub is_default: bool,
    /// Where a style menu lists it ([`DocumentTree::character_gallery`]).
    #[serde(skip_serializing_if = "StyleGallery::is_unset")]
    pub gallery: StyleGallery,
    /// Issue #1301 — as [`crate::ParagraphStyle::source_xml`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_xml: Option<String>,
}

/// [`DocumentTree::char_styles`]: by `w:styleId`.
pub type CharacterStyles = HashMap<String, CharacterStyle>;

/// Word's id of the default character style.
pub const DEFAULT_CHARACTER_STYLE: &str = "DefaultParagraphFont";

/// Word's id of the style of a comment's mark in the text.
pub const COMMENT_MARK_STYLE: &str = "CommentReference";

/// The built-in character styles a style menu offers in a document that
/// does not define them (Word's `w:qFormat` built-ins), by id.
pub const OFFERED_CHARACTER_STYLES: [&str; 7] = [
    "SubtleEmphasis",
    "Emphasis",
    "IntenseEmphasis",
    "Strong",
    "SubtleReference",
    "IntenseReference",
    "BookTitle",
];

/// Word's built-in definition of the character style `id`, based on the
/// document's default character style `default` (`None`: Word has no such
/// built-in, or it formats nothing the model holds). `CommentReference`,
/// `FootnoteReference`, `EndnoteReference` and `Hyperlink` are not offered
/// ([`OFFERED_CHARACTER_STYLES`]): they are the styles a saved document's
/// reference runs name.
pub fn builtin_character_style(id: &str, default: &str) -> Option<CharacterStyle> {
    let run = |bold: bool, italic: bool, small_caps: bool| {
        SpanStyle {
            bold: bold.then_some(true),
            italic: italic.then_some(true),
            small_caps: small_caps.then_some(true),
            ..SpanStyle::default()
        }
        .with_cs_twins()
    };
    let (name, run) = match id {
        DEFAULT_CHARACTER_STYLE => ("Default Paragraph Font", SpanStyle::default()),
        "SubtleEmphasis" => ("Subtle Emphasis", GREY_QUOTE.on(run(false, true, false))),
        "Emphasis" => ("Emphasis", run(false, true, false)),
        "IntenseEmphasis" => ("Intense Emphasis", ACCENT.on(run(false, true, false))),
        "Strong" => ("Strong", run(true, false, false)),
        "SubtleReference" => (
            "Subtle Reference",
            GREY_REFERENCE.on(run(false, false, true)),
        ),
        "IntenseReference" => ("Intense Reference", ACCENT.on(run(true, false, true))),
        "BookTitle" => ("Book Title", run(true, true, false)),
        "FootnoteReference" => ("footnote reference", superscript()),
        "EndnoteReference" => ("endnote reference", superscript()),
        COMMENT_MARK_STYLE => (
            "annotation reference",
            SpanStyle {
                font_size: Some(8.0),
                font_size_cs: Some(8.0),
                ..SpanStyle::default()
            },
        ),
        /* Issue #846 — the look of a link: the theme's colour for one. */
        "Hyperlink" => (
            "Hyperlink",
            SpanStyle {
                color: Some(LINK_COLOR),
                color_theme: Some(Box::new(ThemeColorRef {
                    color: "hyperlink".into(),
                    ..ThemeColorRef::default()
                })),
                underline: Some(UnderlineStyle::Single),
                ..SpanStyle::default()
            },
        ),
        _ => return None,
    };
    let is_default = id == DEFAULT_CHARACTER_STYLE;
    Some(CharacterStyle {
        id: id.into(),
        name: name.into(),
        based_on: (!is_default).then(|| default.into()),
        run,
        link: None,
        is_default,
        gallery: builtin_character_gallery(name),
        source_xml: None,
    })
}

fn superscript() -> SpanStyle {
    SpanStyle {
        vert_align: Some(VertAlign::Superscript),
        ..SpanStyle::default()
    }
}

/// The run formatting of the character style `id`: its `<w:basedOn>` chain
/// folded root first (cycle-safe, capped at [`MAX_STYLE_CHAIN`]), without
/// the document defaults. `None` when the table does not define it.
pub fn fold_character_style<'a>(
    styles: &'a CharacterStyles,
    id: &str,
) -> Option<Cow<'a, SpanStyle>> {
    let mut chain: Vec<&CharacterStyle> = vec![styles.get(id)?];
    while chain.len() < MAX_STYLE_CHAIN
        && let Some(parent) = chain[chain.len() - 1]
            .based_on
            .as_deref()
            .and_then(|p| styles.get(p))
        && !chain.iter().any(|s| std::ptr::eq(*s, parent))
    {
        chain.push(parent);
    }
    /* Most styles are based on a default style that formats nothing. */
    let plain = SpanStyle::default();
    let mut levels = chain.into_iter().rev().filter(|s| s.run != plain);
    let Some(first) = levels.next() else {
        return Some(Cow::Owned(plain));
    };
    let mut run = Cow::Borrowed(&first.run);
    for style in levels {
        run = Cow::Owned(run.into_owned().merged_with(style.run.clone()));
    }
    Some(run)
}

/// One toggle property of a run style.
type Toggle = fn(&SpanStyle) -> Option<bool>;

/// `style` with every toggle property (module docs) read from `value`.
fn with_toggles(style: SpanStyle, value: impl Fn(Toggle) -> Option<bool>) -> SpanStyle {
    let letters = LetterLook {
        outline: value(|s| s.letters.outline),
        shadow: value(|s| s.letters.shadow),
        emboss: value(|s| s.letters.emboss),
        imprint: value(|s| s.letters.imprint),
        ..style.letters.clone()
    };
    SpanStyle {
        letters,
        bold: value(|s| s.bold),
        bold_cs: value(|s| s.bold_cs),
        italic: value(|s| s.italic),
        italic_cs: value(|s| s.italic_cs),
        strike: value(|s| s.strike),
        caps: value(|s| s.caps),
        small_caps: value(|s| s.small_caps),
        vanish: value(|s| s.vanish),
        ..style
    }
}

/// `style` (the folded formatting of one style and its chain) over `below`
/// (what the levels under it give the text): plain properties replace, toggle
/// properties toggle (module docs). `defaults` is the document's
/// `<w:rPrDefault>`: a property it turns on stays on.
pub(crate) fn over_level_below(
    below: SpanStyle,
    style: &SpanStyle,
    defaults: Option<&SpanStyle>,
) -> SpanStyle {
    let plain = below.clone().merged_with(style.clone());
    with_toggles(plain, |toggle| {
        let under = toggle(&below);
        if toggle(style) != Some(true) || defaults.and_then(toggle) == Some(true) {
            under
        } else {
            Some(under != Some(true))
        }
    })
}

/// [`over_level_below`] for a CHARACTER style.
pub(crate) fn over_paragraph_level(
    below: SpanStyle,
    character: &SpanStyle,
    defaults: Option<&SpanStyle>,
) -> SpanStyle {
    let rtl = below.rtl;
    SpanStyle {
        /* A style's `<w:rPr>` names no character style. */
        char_style: None,
        /* Issue #852 — Word ignores `<w:rtl/>` in a character style
        (measured 2026-12-24); a paragraph style's counts. */
        rtl,
        ..over_level_below(below, character, defaults)
    }
}

impl SpanStyle {
    /// Issue #801 — the formatting PATCH that puts text in the character
    /// style `id`, or, `None`, in none (the document's default one). It is
    /// applied like every other run formatting — `apply_style_targets`, its
    /// tracked twin, the formatting armed for typing — and leaves the text's
    /// direct formatting alone, as Word does. "In none" is an EMPTY id: a
    /// patch has to say it, a run never holds it ([`Self::merged_with`]).
    pub fn char_style_patch(id: Option<&str>) -> SpanStyle {
        SpanStyle {
            char_style: Some(id.unwrap_or_default().to_owned()),
            ..SpanStyle::default()
        }
    }

    /// The character style after `patch` (see [`Self::char_style_patch`]).
    pub(crate) fn patched_char_style(
        current: Option<String>,
        patch: Option<String>,
    ) -> Option<String> {
        match patch {
            Some(id) => (!id.is_empty()).then_some(id),
            None => current,
        }
    }
}

impl DocumentTree {
    /// Word's definition of the character style `id` as THIS document gets it
    /// ([`builtin_character_style`], [`settle`]).
    pub fn builtin_char_style(&self, id: &str, default: &str) -> Option<CharacterStyle> {
        let mut def = builtin_character_style(id, default)?;
        settle(&mut def.run, self.theme.as_deref());
        Some(def)
    }

    /// Issue #801 — the character style the id `id` (what the style menu
    /// sends) names in THIS document, with the tree that defines it: the
    /// table's style of that id, else the one carrying Word's built-in NAME
    /// for it (a localized id: `Emphasis` as `Hervorhebung`), else Word's
    /// built-in definition, materialized together with the default character
    /// style it is based on (module docs). An id nothing knows comes back
    /// unchanged and stays unknown.
    pub fn with_char_style_for(&self, id: &str) -> (Self, String) {
        if self.char_styles.contains_key(id) {
            return (self.clone(), id.to_owned());
        }
        let default = self.default_char_style_id();
        if id == DEFAULT_CHARACTER_STYLE {
            /* Whatever the document calls its own. */
            let mut out = self.clone();
            if default.is_none() {
                out.add_default_char_style();
                out.styles_dirty = true;
            }
            let id = out.default_char_style_id().unwrap_or_else(|| id.to_owned());
            return (out, id);
        }
        let Some(mut def) =
            self.builtin_char_style(id, default.as_deref().unwrap_or(DEFAULT_CHARACTER_STYLE))
        else {
            /* The character half of a built-in paragraph style the document
            does not hold yet (`Heading1Char`). */
            return id
                .strip_suffix("Char")
                .and_then(|style| self.with_character_half(style))
                .filter(|(_, half)| half == id)
                .unwrap_or_else(|| (self.clone(), id.to_owned()));
        };
        if let Some(found) = self.char_style_named(&def.name) {
            return (self.clone(), found);
        }
        let mut out = self.clone();
        if default.is_none() {
            out.add_default_char_style();
        }
        let id = out.free_style_id(id);
        def.id.clone_from(&id);
        out.char_styles.insert(id.clone(), def);
        out.styles_dirty = true;
        (out, id)
    }

    /// The id of the document's default character style, when it defines one.
    pub fn default_char_style_id(&self) -> Option<String> {
        self.char_styles
            .values()
            .filter(|s| s.is_default)
            .map(|s| &s.id)
            .min()
            .cloned()
    }

    /// The document's own style for Word's built-in character style `id`, as
    /// [`Self::with_char_style_for`] finds it; `None` when it has none.
    pub fn char_style_answering_to(&self, id: &str) -> Option<String> {
        if self.char_styles.contains_key(id) {
            return Some(id.to_owned());
        }
        self.char_style_named(&builtin_character_style(id, "")?.name)
    }

    /// The character style whose `<w:name>` is `name` (Word stores built-in
    /// names in English whatever the id): the smallest id of several.
    pub fn char_style_named(&self, name: &str) -> Option<String> {
        self.char_styles
            .values()
            .filter(|s| s.name.eq_ignore_ascii_case(name))
            .map(|s| &s.id)
            .min()
            .cloned()
    }

    /// Word's `Default Paragraph Font` (it formats nothing, so no text
    /// moves) as the document's default character style.
    fn add_default_char_style(&mut self) {
        let id = self.free_style_id(DEFAULT_CHARACTER_STYLE);
        if let Some(mut def) = builtin_character_style(DEFAULT_CHARACTER_STYLE, "") {
            def.id.clone_from(&id);
            self.char_styles.insert(id, def);
        }
    }

    /// `wanted`, or `wanted1`, `wanted2`, … — an id no style of any type
    /// has (`w:styleId` is one namespace for all of them).
    pub(crate) fn free_style_id(&self, wanted: &str) -> String {
        let taken = |id: &str| {
            self.styles.contains_key(id)
                || self.char_styles.contains_key(id)
                || self.table_styles.contains_key(id)
        };
        if !taken(wanted) {
            return wanted.to_owned();
        }
        (1u32..)
            .map(|n| format!("{wanted}{n}"))
            .find(|id| !taken(id))
            .unwrap_or_else(|| wanted.to_owned())
    }

    /// Issue #801 — the character half of the paragraph style `id`
    /// (`<w:link>`), when the document defines both and the two name each
    /// other's type.
    pub fn character_half(&self, id: &str) -> Option<&CharacterStyle> {
        self.char_styles.get(self.styles.get(id)?.link.as_deref()?)
    }

    /// Whether the paragraph style `id` says anything of its text beyond what
    /// the default paragraph style says of all.
    pub(crate) fn formats_text(&self, id: &str) -> bool {
        let chain = self.style_cascade().chain(Some(id));
        chain
            .iter()
            .any(|s| !s.is_default && s.run != SpanStyle::default())
    }

    /// Issue #1399 — what lies beneath the character half of a style based on
    /// `parent`: the half of the nearest style there that has one, as Word has
    /// it, else the default character style; and the text formatting of the
    /// styles without one on the way. The default paragraph style's is every
    /// text's and stays out.
    pub(crate) fn beneath_half(&self, parent: Option<&str>) -> (Option<String>, SpanStyle) {
        let mut says = SpanStyle::default();
        let parent = parent.filter(|id| self.styles.contains_key(*id));
        let chain = parent.map(|id| self.style_cascade().chain(Some(id)));
        for style in chain.into_iter().flatten() {
            if style.is_default {
                break;
            }
            if let Some(half) = self.character_half(&style.id) {
                return (Some(half.id.clone()), says);
            }
            says = style.run.clone().merged_with(says);
        }
        (self.default_char_style_id(), says)
    }

    /// What the character half of the paragraph style `id` is based on and says
    /// when it is made ([`Self::beneath_half`]).
    fn half_as_made(&self, id: &str) -> Option<(Option<String>, SpanStyle)> {
        let style = self.styles.get(id)?;
        let (based_on, says) = self.beneath_half(style.based_on.as_deref());
        Some((based_on, says.merged_with(style.run.clone())))
    }

    /// Issue #1399 — the paragraph style `id` has changed since `before`, or is
    /// gone. The halves of the styles based on it hold a copy of what those
    /// beneath without a half say: it is made anew. A half that said something
    /// else in `before` is left alone.
    pub(crate) fn renew_halves_over(&mut self, id: &str, before: &Self) {
        for heir in before.heirs_of_style(id) {
            let Some(half) = before.character_half(heir) else {
                continue;
            };
            let said = Some((half.based_on.clone(), half.run.clone()));
            let now = self.half_as_made(heir);
            if now == said || before.half_as_made(heir) != said {
                continue;
            }
            if let Some((based_on, run)) = now
                && let Some(half) = self.char_styles.get_mut(&half.id)
            {
                half.based_on = based_on;
                half.run = run;
            }
        }
    }

    /// Give the just materialized paragraph style `id` the character half Word
    /// defines with it (`Heading1` → `Heading1Char`, named `heading 1 Char`):
    /// the same run formatting, linked both ways, and based as it is.
    pub(crate) fn add_character_half(&mut self, id: &str) {
        let Some(style) = self.styles.get(id) else {
            return;
        };
        if style.link.is_some() {
            return;
        }
        let name = style_display_name(id, &style.name);
        if self.default_char_style_id().is_none() {
            self.add_default_char_style();
        }
        let Some((based_on, run)) = self.half_as_made(id) else {
            return;
        };
        let half = self.free_style_id(&format!("{id}Char"));
        let plain = format!("{name} Char");
        let name = std::iter::once(plain.clone())
            .chain((1u32..).map(|n| format!("{plain}{n}")))
            .find(|name| !self.style_named(name, None))
            .unwrap_or(plain);
        self.char_styles.insert(
            half.clone(),
            CharacterStyle {
                id: half.clone(),
                name,
                based_on,
                run,
                link: Some(id.to_owned()),
                is_default: false,
                gallery: StyleGallery {
                    ui_priority: self.styles[id].gallery.ui_priority,
                    ..StyleGallery::default()
                },
                source_xml: None,
            },
        );
        if let Some(style) = self.styles.get_mut(id) {
            style.link = Some(half);
        }
    }

    /// Issue #801 — the character style a style applied to PART of a
    /// paragraph acts through, with the tree that defines it: the paragraph
    /// style `id`'s linked half — of a built-in the document does not hold
    /// yet too. `None` when `id` has no character half (`Normal`, an
    /// author's paragraph style without `<w:link>`): it formats the whole
    /// paragraph.
    pub fn with_character_half(&self, id: &str) -> Option<(Self, String)> {
        let (doc, id) = self.with_style_for(id);
        let half = doc.character_half(&id)?.id.clone();
        Some((doc, half))
    }

    /// The text (and mark) `target` covers of `para`, out of the character
    /// half of a linked style: such text IS in that paragraph style — the
    /// style menu names it so — and a paragraph style applied to it takes the
    /// place of the one it was in ([`Self::set_paragraph_style`]).
    pub(crate) fn take_out_of_linked_halves(&self, para: &mut Paragraph, target: &RangeTarget) {
        let in_half = |style: &SpanStyle| {
            let named = style.char_style.as_deref();
            named.is_some_and(|id| self.char_styles.get(id).is_some_and(|s| s.link.is_some()))
        };
        if para.spans.iter().any(|run| in_half(&run.style)) {
            *para = para.restyle_with(target.lo, target.hi, |mut style| {
                if in_half(&style) {
                    style.char_style = None;
                }
                style
            });
        }
        if target.mark
            && let Some(mark) = para.mark_style.as_deref_mut().filter(|m| in_half(m))
        {
            mark.char_style = None;
        }
    }

    /// What the character style `id` gives text of a `style_id` paragraph,
    /// as direct formatting would say it: its formatting with the toggle
    /// properties settled against the paragraph's style. `None` when the
    /// document does not define it.
    pub fn character_look(&self, style_id: Option<&str>, id: &str) -> Option<SpanStyle> {
        let character = fold_character_style(&self.char_styles, id)?.into_owned();
        let shown = over_paragraph_level(
            self.resolve_style_run_cascade(style_id),
            &character,
            Some(&self.style_run_defaults),
        );
        Some(with_toggles(character.clone(), |toggle| {
            toggle(&character)
                .filter(|on| *on)
                .and_then(|_| toggle(&shown))
        }))
    }

    /// The formatting `own` of a run in a `style_id` paragraph for a format
    /// without character styles (HTML): what its style gives it
    /// ([`Self::character_look`]) under its own.
    pub fn run_look<'a>(&self, style_id: Option<&str>, own: &'a SpanStyle) -> Cow<'a, SpanStyle> {
        match own
            .char_style
            .as_deref()
            .and_then(|id| self.character_look(style_id, id))
        {
            Some(style) => Cow::Owned(style.merged_with(own.clone())),
            None => Cow::Borrowed(own),
        }
    }

    /// Every character style the document's text names: its runs and
    /// paragraph marks in every story (table cells at any depth, headers,
    /// footers, notes, text boxes), the formatting a tracked change recorded
    /// included — what a style list counts as "in use" and what a saved
    /// package has to define (issue #627).
    pub fn named_character_styles(&self) -> BTreeSet<&str> {
        let mut out = BTreeSet::new();
        for (_, blocks) in self.stories() {
            for_each_paragraph_nested(blocks, &mut |_, p| {
                let recorded = p.revisions.iter().chain(&p.mark_revisions);
                out.extend(
                    p.spans
                        .iter()
                        .map(|run| &run.style)
                        .chain(p.mark_style.as_deref())
                        .chain(recorded.filter_map(|r| r.prev_attrs.as_ref()))
                        .filter_map(|style| style.char_style.as_deref()),
                );
            });
        }
        out
    }

    /// Issue #801 — the character style ALL the text of `targets` is in: what
    /// a style list shows for a selection. `None` when it is in none (the
    /// default one counts as none, a name the document does not define too) or
    /// in several.
    pub fn char_style_over(&self, targets: &[RangeTarget]) -> Option<&str> {
        let mut common: Option<&str> = None;
        for t in targets {
            let Some(p) = self.paragraph_at_path(&t.path) else {
                continue;
            };
            let mut runs: Vec<Option<&SpanStyle>> = Vec::new();
            let mut at = t.lo;
            for run in p.spans.iter().filter(|r| r.start < t.hi && r.end > t.lo) {
                /* Text no span covers has no formatting of its own. */
                if run.start > at {
                    return None;
                }
                runs.push(Some(&run.style));
                at = run.end;
            }
            if at < t.hi || (t.mark && p.text.is_empty()) {
                runs.push(p.mark_style.as_deref().filter(|_| p.text.is_empty()));
            }
            for run in runs {
                let id = run?.char_style.as_deref()?;
                if *common.get_or_insert(id) != id {
                    return None;
                }
            }
        }
        common.filter(|id| self.char_styles.get(*id).is_some_and(|s| !s.is_default))
    }

    /// Issue #801 — [`Self::try_modify_style`] for a character style: the
    /// run formatting, parent and name of the definition. Its runs hold
    /// nothing of it, so they show the new definition at once. `None` when
    /// nothing changes (or no such style).
    pub fn try_modify_char_style(
        &self,
        id: &str,
        run_patch: Option<SpanStyle>,
        based_on: Option<Option<String>>,
        display_name: Option<String>,
    ) -> Option<Self> {
        let current = self.char_styles.get(id)?;
        let mut def = current.clone();
        if let Some(patch) = &run_patch {
            def.run = def.run.merged_with(patch.clone());
        }
        if let Some(parent) = based_on {
            def.based_on = parent;
        }
        if let Some(name) = display_name {
            def.name = name;
        }
        if def == *current {
            return None;
        }
        let mut out = self.clone();
        /* The other half of a linked style has the same run formatting. */
        if let (Some(patch), Some(half)) = (
            run_patch,
            def.link.as_deref().and_then(|l| out.styles.get_mut(l)),
        ) {
            half.run = half.run.clone().merged_with(patch);
        }
        out.char_styles.insert(id.to_owned(), def);
        out.styles_dirty = true;
        out.refold_derived_char_styles();
        Some(out)
    }

    /// Take over the style tables of `edited`, a story's tree rooted in this
    /// document ([`Self::rooted_in`]): what a command materialized or changed
    /// there — a style of the menu, a link's (issue #846), a table's (issue
    /// #864) — is the document's.
    pub fn adopt_styles_of(&mut self, edited: &Self) {
        self.styles.clone_from(&edited.styles);
        self.char_styles.clone_from(&edited.char_styles);
        self.table_styles.clone_from(&edited.table_styles);
        self.styles_dirty |= edited.styles_dirty;
    }

    /// Re-derive the two folded character styles the tree keeps apart — the
    /// default one ([`Self::default_char_style`]) and the line numbers'
    /// ([`Self::line_number_style`]) — after a definition changed or an
    /// importer filled the table.
    pub fn refold_derived_char_styles(&mut self) {
        let fold =
            |id: Option<String>| fold_character_style(&self.char_styles, &id?).map(Cow::into_owned);
        let default = self.default_char_style_id().map(|id| fold(Some(id)));
        let line_numbers = self
            .char_styles
            .contains_key("LineNumber")
            .then(|| "LineNumber".to_owned())
            .or_else(|| self.char_style_named("line number"))
            .map(|id| fold(Some(id)));
        if let Some(run) = default {
            self.default_char_style = run.filter(|r| *r != SpanStyle::default());
        }
        if let Some(run) = line_numbers {
            self.line_number_style = run;
        }
    }
}
