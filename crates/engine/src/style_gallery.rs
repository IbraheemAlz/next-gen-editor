//! Issue #658 — the paragraph-style GALLERY: which of a document's
//! paragraph styles a style menu lists, under which name, in which order.
//!
//! Word decides what its Styles gallery and style lists show from four
//! `<w:style>` children (ECMA-376 §17.7.4): `<w:qFormat/>` puts a style in
//! the Quick Styles gallery, `<w:uiPriority w:val>` orders a list (lower
//! first, ties by name), `<w:semiHidden/>` keeps a style out of the main
//! user interface (`<w:unhideWhenUsed/>` lets it back once text uses it)
//! and `<w:hidden/>` hides it everywhere. The reader keeps them on
//! [`crate::ParagraphStyle::gallery`]; [`DocumentTree::style_gallery`] is
//! the ONE place that turns them into the list a menu shows, so the UI only
//! renders it:
//!
//! 1. **Listed** — every paragraph style but a `w:hidden` one; a
//!    `w:semiHidden` one only while some paragraph USES it (Word unhides an
//!    `unhideWhenUsed` style on use, and its Styles pane lists the styles in
//!    use whatever their flags — the menu has one list, so "in use" wins),
//!    and a heading once the level above it is used, as in rule 5.
//! 2. **Quick** — the gallery section: `w:qFormat`. A document in which no
//!    paragraph style says `w:qFormat` (LibreOffice writes none) gets
//!    Word's usual gallery: the styles whose NAME is one of Word's quick
//!    built-ins ([`BUILTIN_GALLERY`]).
//! 3. **Order** — quick styles first, then the rest ("More styles"); in each
//!    section the default paragraph style leads, then `uiPriority`
//!    ascending, then the display name, then the id. A style without
//!    `w:uiPriority` takes the priority Word's latent-style exceptions give
//!    its built-in name (`Normal` 0, `heading 1` 9, `Quote` 29, …), else
//!    Word's `w:defUIPriority`, 99.
//! 4. **Name** — [`style_display_name`]: Word stores built-in names in
//!    lowercase English (`heading 1`) whatever the UI language and shows
//!    them title-cased (`Heading 1`); every other name shows as written,
//!    an unnamed style by its id.
//! 5. **Latent built-ins** — every Word built-in `ApplyStyle` can
//!    materialize (`builtin_styles::BUILTIN_PARAGRAPH_STYLES`, issue #785:
//!    `Normal`, `No Spacing`, `Title`, `Subtitle`, `Heading 1`–`9`, the two
//!    quotes, `List Paragraph`) is offered even in a
//!    document whose `styles.xml` does not define it (Word lists them as
//!    latent styles until used; an engine-authored document has no style
//!    table at all), unless the table holds a style of that id or that
//!    built-in name (any default paragraph style stands for `Normal`). They
//!    sit in the Quick Styles section, except `Heading 4`–`9`: Word unhides
//!    a heading level once the level above it is used, so each joins the
//!    section then ([`LATENT_HEADINGS_UP_FRONT`]) and is listed under "More
//!    styles" until then. Applying one sends its id through `ApplyStyle`,
//!    which materializes Word's definition — a latent entry previews that
//!    definition, and the materialized style carries Word's gallery
//!    metadata ([`builtin_gallery`]), so it stays where it was listed.
//!
//! Issue #801 — [`DocumentTree::character_gallery`] is the same list for the
//! CHARACTER styles, by the same rules. Two differences: the default one leads
//! and is always there (applying it takes text out of every other), and the
//! character half of a linked paragraph style (`Heading 1 Char`) is listed as
//! that style ([`GalleryEntry::character_half`]), never apart, as in Word.
//!
//! Read-only: nothing here changes the model. The gallery metadata itself
//! is never edited by a command; the `.docx` writer keeps a source style's
//! `<w:uiPriority>` / `<w:qFormat>` / … bytes and writes the model's flags
//! for a style it builds from the table.

use serde::{Deserialize, Serialize};

use crate::builtin_styles::BUILTIN_PARAGRAPH_STYLES;
use crate::char_styles::{CharacterStyle, DEFAULT_CHARACTER_STYLE, OFFERED_CHARACTER_STYLES};
use crate::{DocumentTree, ParagraphStyle, SpanStyle};

/// Word's `w:defUIPriority` (every Word template's `<w:latentStyles>`): the
/// priority of a style that names none and has no built-in exception.
pub const DEFAULT_UI_PRIORITY: i32 = 99;

/// Issue #658 — a paragraph style's user-interface metadata, the
/// `<w:style>` children that decide whether and where a style menu lists
/// it. All unset (`Default`) for a style the reader found none on and for
/// every engine-authored style.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
#[serde(default)]
pub struct StyleGallery {
    /// `<w:uiPriority w:val>`: lower sorts first. `None` when absent.
    pub ui_priority: Option<i32>,
    /// `<w:qFormat/>`: a Quick Style (the gallery section).
    pub q_format: bool,
    /// `<w:semiHidden/>`: kept out of the main user interface.
    pub semi_hidden: bool,
    /// `<w:unhideWhenUsed/>`: `semi_hidden` lifts once text uses it.
    pub unhide_when_used: bool,
    /// `<w:hidden/>`: never shown in the user interface.
    pub hidden: bool,
}

impl StyleGallery {
    /// Nothing set — what serde skips, so a pre-#658 snapshot (and every
    /// engine-authored style) encodes unchanged.
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }
}

/// Word's latent-style exceptions for the built-in paragraph styles a
/// gallery cares about, by built-in NAME (compared case-insensitively):
/// `(name, uiPriority, qFormat)`. Supplies the priority of a style that
/// names none, and the quick set of a document that marks none.
pub const BUILTIN_GALLERY: &[(&str, i32, bool)] = &[
    ("Normal", 0, true),
    ("No Spacing", 1, true),
    ("heading 1", 9, true),
    ("heading 2", 9, true),
    ("heading 3", 9, true),
    ("heading 4", 9, true),
    ("heading 5", 9, true),
    ("heading 6", 9, true),
    ("heading 7", 9, true),
    ("heading 8", 9, true),
    ("heading 9", 9, true),
    ("Title", 10, true),
    ("Subtitle", 11, true),
    ("Quote", 29, true),
    ("Intense Quote", 30, true),
    ("List Paragraph", 34, true),
    ("caption", 35, true),
    ("Bibliography", 37, false),
    ("TOC Heading", 39, true),
    ("toc 1", 39, false),
    ("toc 2", 39, false),
    ("toc 3", 39, false),
    ("toc 4", 39, false),
    ("toc 5", 39, false),
    ("toc 6", 39, false),
    ("toc 7", 39, false),
    ("toc 8", 39, false),
    ("toc 9", 39, false),
    ("header", 99, false),
    ("footer", 99, false),
];

/// Issue #801 — [`BUILTIN_GALLERY`] for Word's built-in CHARACTER styles.
pub const BUILTIN_CHARACTER_GALLERY: &[(&str, i32, bool)] = &[
    ("Default Paragraph Font", 1, false),
    ("Subtle Emphasis", 19, true),
    ("Emphasis", 20, true),
    ("Intense Emphasis", 21, true),
    ("Strong", 22, true),
    ("Subtle Reference", 31, true),
    ("Intense Reference", 32, true),
    ("Book Title", 33, true),
];

fn builtin_character_entry(name: &str) -> Option<(i32, bool)> {
    BUILTIN_CHARACTER_GALLERY
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, priority, quick)| (priority, quick))
}

/// Issue #801 — the gallery metadata Word writes on its built-in character
/// style named `name`: its `w:uiPriority` and `w:qFormat`; the default one
/// and the reference styles (`footnote reference`, `annotation reference`)
/// stay out of the user interface until used, `Hyperlink` only asks to come
/// up then.
pub fn builtin_character_gallery(name: &str) -> StyleGallery {
    let (priority, quick) = builtin_character_entry(name).unwrap_or((DEFAULT_UI_PRIORITY, false));
    StyleGallery {
        ui_priority: Some(priority),
        q_format: quick,
        semi_hidden: !quick && name != "Hyperlink",
        unhide_when_used: !quick,
        hidden: false,
    }
}

/// Rule 5 — the latent built-in headings shown in the Quick Styles
/// section up front: Heading 1–3, the levels a keyboard shortcut applies
/// (Ctrl+Alt+1 / 2 / 3, #748). A deeper level joins them once the level
/// above it is in use (Word's unhide-when-used chain), and is listed under
/// "More styles" until then.
pub const LATENT_HEADINGS_UP_FRONT: u8 = 3;

/// The level of a built-in heading NAME (`heading 4` → 4), `None` for any
/// other name.
fn heading_level(builtin_name: &str) -> Option<u8> {
    let level = builtin_name
        .trim()
        .to_ascii_lowercase()
        .strip_prefix("heading ")?
        .parse::<u8>()
        .ok()?;
    (1..=9).contains(&level).then_some(level)
}

fn builtin_entry(name: &str) -> Option<(i32, bool)> {
    BUILTIN_GALLERY
        .iter()
        .find(|(n, _, _)| n.eq_ignore_ascii_case(name))
        .map(|&(_, priority, quick)| (priority, quick))
}

/// Issue #658 × #785 — the gallery metadata Word writes on its built-in
/// definition of the style named `name` (what a style materialized on
/// first use carries, so it stays where the gallery listed it):
/// `w:uiPriority` (none for `Normal`, whose priority is the latent 0),
/// `w:qFormat`, and `w:unhideWhenUsed` on `heading 2`-`9`, `toc 1`-`9`, `caption`,
/// `header` and `footer` (semi-hidden latent styles until used). Unset for a name Word has no
/// exception for.
pub fn builtin_gallery(name: &str) -> StyleGallery {
    let Some((priority, quick)) = builtin_entry(name) else {
        return StyleGallery::default();
    };
    let lower = name.to_ascii_lowercase();
    StyleGallery {
        ui_priority: (lower != "normal").then_some(priority),
        q_format: quick,
        unhide_when_used: (lower.starts_with("heading ") && lower != "heading 1")
            || lower.starts_with("toc ") && !quick
            || ["caption", "header", "footer"].contains(&lower.as_str()),
        ..StyleGallery::default()
    }
}

/// Word's UI spelling of the built-in names it stores in lowercase.
fn builtin_ui_name(name: &str) -> Option<String> {
    let lower = name.trim().to_ascii_lowercase();
    let numbered = |prefix: &str, shown: &str| {
        let n = lower.strip_prefix(prefix)?;
        (n.len() == 1 && n.as_bytes()[0].is_ascii_digit() && n != "0")
            .then(|| format!("{shown}{n}"))
    };
    if let Some(s) = numbered("heading ", "Heading ")
        .or_else(|| numbered("toc ", "TOC "))
        .or_else(|| numbered("index ", "Index "))
    {
        return Some(s);
    }
    let shown = match lower.as_str() {
        "caption" => "Caption",
        "header" => "Header",
        "footer" => "Footer",
        "footnote text" => "Footnote Text",
        "endnote text" => "Endnote Text",
        "annotation text" => "Comment Text",
        "annotation subject" => "Comment Subject",
        "normal indent" => "Normal Indent",
        "index heading" => "Index Heading",
        "table of figures" => "Table of Figures",
        "table of authorities" => "Table of Authorities",
        "toa heading" => "TOA Heading",
        "envelope address" => "Envelope Address",
        "envelope return" => "Envelope Return",
        "macro" => "Macro Text",
        "page number" => "Page Number",
        "line number" => "Line Number",
        "footnote reference" => "Footnote Reference",
        "endnote reference" => "Endnote Reference",
        "annotation reference" => "Comment Reference",
        _ => return None,
    };
    Some(shown.to_owned())
}

/// Word's names of paragraph, character and list styles beside the ones above
/// (`<w:latentStyles>` of its templates, and what its menu calls some), in lower
/// case, with the highest number one of them ends in: `List Bullet 5`.
const OTHER_NAMES: &[(&str, u8)] = &[
    ("balloon text", 1),
    ("block text", 1),
    ("body text", 3),
    ("body text first indent", 2),
    ("body text indent", 3),
    ("closing", 1),
    ("comment reference", 1),
    ("comment subject", 1),
    ("comment text", 1),
    ("date", 1),
    ("document map", 1),
    ("e-mail signature", 1),
    ("followedhyperlink", 1),
    ("hashtag", 1),
    ("html acronym", 1),
    ("html address", 1),
    ("html bottom of form", 1),
    ("html cite", 1),
    ("html code", 1),
    ("html definition", 1),
    ("html keyboard", 1),
    ("html preformatted", 1),
    ("html sample", 1),
    ("html top of form", 1),
    ("html typewriter", 1),
    ("html variable", 1),
    ("hyperlink", 1),
    ("list", 5),
    ("list bullet", 5),
    ("list continue", 5),
    ("list number", 5),
    ("macro text", 1),
    ("mention", 1),
    ("message header", 1),
    ("no list", 1),
    ("normal (web)", 1),
    ("note heading", 1),
    ("outline list 1", 1),
    ("outline list", 3),
    ("placeholder text", 1),
    ("plain text", 1),
    ("revision", 1),
    ("salutation", 1),
    ("signature", 1),
    ("smart hyperlink", 1),
    ("smart link", 1),
    ("unresolved mention", 1),
];

/// Issue #1298 — whether Word has a paragraph, character or list style of its
/// own by the name `name`, as a file or as a menu spells it.
pub fn is_builtin_name(name: &str) -> bool {
    let name = name.trim();
    let lower = name.to_ascii_lowercase();
    let numbered = lower
        .rsplit_once(' ')
        .and_then(|(stem, n)| Some((stem, n.parse::<u8>().ok()?)));
    let is = |&(word, last): &(&str, u8)| {
        word == lower || numbered.is_some_and(|(stem, n)| stem == word && (2..=last).contains(&n))
    };
    builtin_entry(name).is_some()
        || builtin_character_entry(name).is_some()
        || builtin_ui_name(name).is_some()
        || OTHER_NAMES.iter().any(is)
}

/// The name a style menu shows for the style `id` whose `<w:name>` is
/// `name` (empty when it has none): a lowercase Word built-in name in
/// Word's UI spelling (`heading 1` → `Heading 1`, `annotation text` →
/// `Comment Text`), any other name as written, an unnamed style its id.
pub fn style_display_name(id: &str, name: &str) -> String {
    if name.trim().is_empty() {
        return id.to_owned();
    }
    builtin_ui_name(name).unwrap_or_else(|| name.to_owned())
}

/// One row of the gallery ([`DocumentTree::style_gallery`],
/// [`DocumentTree::character_gallery`]).
#[derive(Debug, Clone, PartialEq)]
pub struct GalleryEntry {
    /// The `w:styleId` `ApplyStyle` / `ApplyCharacterStyle` takes.
    pub id: String,
    /// What the menu shows ([`style_display_name`]).
    pub name: String,
    /// In the Quick Styles section (else "More styles").
    pub quick: bool,
    /// A Word built-in the document does not define (rule 5).
    pub latent: bool,
    /// The document's default paragraph style — what a paragraph naming
    /// no style is formatted with (or, when the table has none, the latent
    /// `Normal`); of the character styles, the default one of those.
    pub is_default: bool,
    /// Issue #1300 — one of the user's own, which can be deleted
    /// ([`DocumentTree::is_own_style`]).
    pub own: bool,
    /// Issue #801 — the id of a paragraph style's character half
    /// (`<w:link>`): what text this style was applied to alone names.
    pub character_half: Option<String>,
    /// Issue #844 — the built-in id a command names this paragraph style by
    /// ([`DocumentTree::style_answering_to`]): `Heading1` for the
    /// `berschrift1` of a German document.
    pub builtin_id: Option<&'static str>,
    /// The style's resolved TEXT formatting — docDefaults → its `basedOn`
    /// chain's `<w:rPr>` → the default character style
    /// ([`crate::StyleCascade::text_style`]) — for a preview; for a latent
    /// entry, Word's built-in definition over the default paragraph style
    /// (what applying it materializes, #785).
    pub preview: Option<SpanStyle>,
}

impl DocumentTree {
    /// Every paragraph-style id some paragraph of the document names,
    /// whatever story it stands in.
    pub(crate) fn used_paragraph_styles(&self) -> std::collections::HashSet<&str> {
        let mut used = std::collections::HashSet::new();
        self.for_each_paragraph_anywhere(&mut |p| used.extend(p.style_id.as_deref()));
        used
    }

    /// Issue #658 — the paragraph styles a style menu lists, in order
    /// (module docs: listed, quick, order, name, latent built-ins).
    pub fn style_gallery(&self) -> Vec<GalleryEntry> {
        let used = self.used_paragraph_styles();
        let cascade = self.style_cascade();
        let default_id = cascade.default_style().map(|s| s.id.as_str());
        /* A style of one's own in a document that marks none (issue #1298)
        says nothing of Word's. */
        let marked = |s: &ParagraphStyle| s.gallery.q_format && builtin_entry(&s.name).is_some();
        let any_quick = self.styles.values().any(marked);
        let level_in_use = |level: u8| {
            let name = format!("heading {level}");
            used.contains(format!("Heading{level}").as_str())
                || self
                    .styles
                    .values()
                    .any(|s| s.name.eq_ignore_ascii_case(&name) && used.contains(s.id.as_str()))
        };
        let is_next_heading = |style: &ParagraphStyle| {
            let level = heading_level(&style.name).filter(|level| *level > 1);
            level.is_some_and(|level| level_in_use(level - 1))
        };
        let mut rows: Vec<(i32, GalleryEntry)> = Vec::new();
        for style in self.styles.values() {
            let g = style.gallery;
            let waits = g.semi_hidden && !used.contains(style.id.as_str());
            if g.hidden || (waits && !is_next_heading(style)) {
                continue;
            }
            let builtin = builtin_entry(&style.name);
            let quick = g.q_format || !any_quick && builtin.is_some_and(|(_, quick)| quick);
            let priority = g
                .ui_priority
                .or(builtin.map(|(priority, _)| priority))
                .unwrap_or(DEFAULT_UI_PRIORITY);
            let preview = cascade.text_style(
                &cascade.run(&self.style_run_defaults, Some(style.id.as_str())),
                None,
            );
            rows.push((
                priority,
                GalleryEntry {
                    id: style.id.clone(),
                    name: style_display_name(&style.id, &style.name),
                    quick,
                    latent: false,
                    is_default: default_id == Some(style.id.as_str()),
                    own: self.is_own_style(&style.id),
                    character_half: self.character_half(&style.id).map(|h| h.id.clone()),
                    builtin_id: None,
                    preview: Some(preview),
                },
            ));
        }
        /* Rule 5 — every built-in `ApplyStyle` can materialize (#785, ONE
        table: `BUILTIN_PARAGRAPH_STYLES`) is offered unless a style of the
        table answers to it. */
        let normal = default_id.unwrap_or("Normal");
        for &id in BUILTIN_PARAGRAPH_STYLES.iter() {
            let Some(def) = self.builtin_style(id, normal) else {
                continue;
            };
            if let Some(own) = self.style_answering_to(id) {
                if let Some((_, row)) = rows.iter_mut().find(|(_, row)| row.id == own) {
                    row.builtin_id = Some(id);
                }
                continue;
            }
            let (priority, _) = builtin_entry(&def.name).unwrap_or((DEFAULT_UI_PRIORITY, true));
            let quick = match heading_level(&def.name) {
                Some(level) if level > LATENT_HEADINGS_UP_FRONT => level_in_use(level - 1),
                _ => true,
            };
            /* Issue #785 — applying it materializes Word's definition
            (based on the default paragraph style): the preview is what
            that definition will look like. */
            let base = if def.based_on.is_some() || id == "Normal" {
                cascade.run(&self.style_run_defaults, None)
            } else {
                self.style_run_defaults.clone()
            };
            let preview = cascade.text_style(&base.merged_with(def.run.clone()), None);
            rows.push((
                priority,
                GalleryEntry {
                    id: id.to_owned(),
                    name: style_display_name(id, &def.name),
                    quick,
                    latent: true,
                    is_default: id == "Normal" && default_id.is_none(),
                    own: false,
                    character_half: None,
                    builtin_id: Some(id),
                    preview: Some(preview),
                },
            ));
        }
        rows.sort_by_cached_key(|(priority, e)| {
            (
                !e.quick,
                !e.is_default,
                *priority,
                e.name.to_lowercase(),
                e.id.clone(),
            )
        });
        rows.into_iter().map(|(_, entry)| entry).collect()
    }

    /// Issue #801 — the character styles a style menu lists, in order (module
    /// docs). A row previews its style over the document's body text.
    pub fn character_gallery(&self) -> Vec<GalleryEntry> {
        /* With the built-ins the document lacks: what applying one adds. */
        let mut doc = self.clone();
        for id in std::iter::once(DEFAULT_CHARACTER_STYLE).chain(OFFERED_CHARACTER_STYLES) {
            doc = doc.with_char_style_for(id).0;
        }
        let used = self.named_character_styles();
        let marked =
            |s: &CharacterStyle| s.gallery.q_format && builtin_character_entry(&s.name).is_some();
        let any_quick = self.char_styles.values().any(marked);
        let cascade = doc.style_cascade();
        let body = cascade.run(&doc.style_run_defaults, None);
        let mut rows: Vec<(i32, GalleryEntry)> = Vec::new();
        for style in doc.char_styles.values() {
            let g = style.gallery;
            let in_use = style.is_default || used.contains(style.id.as_str());
            let half = style.link.as_deref().and_then(|p| doc.character_half(p));
            if half.is_some_and(|h| h.id == style.id) || g.hidden || (g.semi_hidden && !in_use) {
                continue;
            }
            let builtin = builtin_character_entry(&style.name);
            let own = SpanStyle::char_style_patch(Some(&style.id));
            rows.push((
                g.ui_priority
                    .or(builtin.map(|(priority, _)| priority))
                    .unwrap_or(DEFAULT_UI_PRIORITY),
                GalleryEntry {
                    id: style.id.clone(),
                    name: style_display_name(&style.id, &style.name),
                    quick: g.q_format || !any_quick && builtin.is_some_and(|(_, quick)| quick),
                    latent: !self.char_styles.contains_key(&style.id),
                    is_default: style.is_default,
                    own: self.is_own_style(&style.id),
                    character_half: None,
                    builtin_id: None,
                    preview: Some(cascade.text_style(&body, Some(&own))),
                },
            ));
        }
        rows.sort_by_cached_key(|(priority, e)| {
            (
                !e.is_default,
                !e.quick,
                *priority,
                e.name.to_lowercase(),
                e.id.clone(),
            )
        });
        rows.into_iter().map(|(_, entry)| entry).collect()
    }
}
