//! Issue #785 — Word's BUILT-IN paragraph styles, materialized on first
//! use. Word knows `Normal`, `Title`, `Subtitle` and `Heading 1`–`9`
//! whether or not a document's `styles.xml` defines them (a document
//! lists most of them only as latent styles until one is used; an
//! engine-authored document has no style table at all). Applying one the
//! table lacks copies Word's built-in definition into the table — what
//! Word does — so the paragraph shows the style, Enter at its end follows
//! its `<w:next>` (every built-in heading, the title and the subtitle
//! continue with the default paragraph style, `Normal`), and the save
//! writes the definition into `styles.xml` (`styles_dirty`).
//!
//! The definitions are Word for the web's (Microsoft 365) built-ins:
//! `Heading 1` 20 pt, `Heading 2` 16 pt, `Heading 3` 14 pt (the oracle
//! read Heading 1 at 20 pt, issue #747), headings in the accent colour
//! `#0F4761` (6–7 `#595959`, 8–9 `#272727`; 4, 6 and 8 italic), each kept
//! with the next paragraph and on one page, with its outline level;
//! `Title` 28 pt, condensed by 0.5 pt; `Subtitle` 14 pt `#595959`. The theme fonts and the
//! theme-colour bindings of Word's definitions are not reproduced (an
//! engine-authored document has no theme): the headings take the body
//! font. A style the table already defines is never touched. Each comes
//! with its linked character half (`Heading1Char`, issue #801,
//! [`crate::char_styles`]).

use crate::{
    DocumentTree, LineHeight, ParaProperties, ParagraphStyle, SpanStyle, StyleCascade, TabKind,
    TabLeader, TabStop,
};

/// Word's built-in paragraph-style ids a style menu offers before a
/// document defines them. [`builtin_paragraph_style`] also knows the ones
/// only a command of their own brings in (`Caption`, `TableofFigures`,
/// `Header`, `Footer`).
pub const BUILTIN_PARAGRAPH_STYLES: [&str; 12] = [
    "Normal", "Title", "Subtitle", "Heading1", "Heading2", "Heading3", "Heading4", "Heading5",
    "Heading6", "Heading7", "Heading8", "Heading9",
];

const ACCENT: [u8; 4] = [0x0F, 0x47, 0x61, 0xFF];
const GREY_MID: [u8; 4] = [0x59, 0x59, 0x59, 0xFF];
const GREY_DARK: [u8; 4] = [0x27, 0x27, 0x27, 0xFF];
const TEXT_2: [u8; 4] = [0x0E, 0x28, 0x41, 0xFF];

fn run(size_pt: Option<f32>, color: Option<[u8; 4]>, italic: bool) -> SpanStyle {
    SpanStyle {
        font_size: size_pt,
        font_size_cs: size_pt,
        color,
        italic: italic.then_some(true),
        italic_cs: italic.then_some(true),
        ..Default::default()
    }
}

/// `<w:spacing>` as Word's definition spells it: the space after always (a
/// `w:after="0"` holds the template's 8 pt off, #623), the space before
/// only where there is one.
fn spaced(before_twips: i32, after_twips: i32) -> ParaProperties {
    let mut p = ParaProperties::default();
    if before_twips != 0 {
        p.set_space_before(before_twips);
    }
    p.set_space_after(after_twips);
    p
}

/// Word's built-in definition of the paragraph style `id`, based on and
/// followed by the default paragraph style `normal` (`None` for an id
/// Word has no built-in for). `Normal` itself formats nothing (the
/// document defaults do).
pub fn builtin_paragraph_style(id: &str, normal: &str) -> Option<ParagraphStyle> {
    let heading = |level: u8| {
        let (before, after, size, color, italic) = match level {
            1 => (360, 80, Some(20.0), ACCENT, false),
            2 => (160, 80, Some(16.0), ACCENT, false),
            3 => (160, 80, Some(14.0), ACCENT, false),
            4 => (80, 40, None, ACCENT, true),
            5 => (80, 40, None, ACCENT, false),
            6 => (40, 0, None, GREY_MID, true),
            7 => (40, 0, None, GREY_MID, false),
            8 => (0, 0, None, GREY_DARK, true),
            _ => (0, 0, None, GREY_DARK, false),
        };
        (
            format!("heading {level}"),
            ParaProperties {
                keep_next: Some(true),
                keep_lines: Some(true),
                outline_level: Some(level - 1),
                ..spaced(before, after)
            },
            run(size, Some(color), italic),
        )
    };
    let (name, para, run) = match id {
        "Normal" => {
            return Some(ParagraphStyle {
                id: id.into(),
                name: "Normal".into(),
                gallery: crate::style_gallery::builtin_gallery("Normal"),
                ..Default::default()
            });
        }
        "Title" => (
            "Title".to_owned(),
            spaced(0, 80),
            SpanStyle {
                /* Issue #855 — condensed by half a point, as Word's. */
                advanced: crate::CharAdvanced {
                    spacing_twips: Some(-10),
                    ..Default::default()
                },
                ..run(Some(28.0), None, false)
            },
        ),
        "Subtitle" => (
            "Subtitle".to_owned(),
            spaced(0, 160),
            run(Some(14.0), Some(GREY_MID), false),
        ),
        /* Issue #866 — what Insert Caption and a table of figures use. */
        "Caption" => (
            "caption".to_owned(),
            ParaProperties {
                line_height: Some(LineHeight::Auto { twips: 240 }),
                ..spaced(0, 200)
            },
            run(Some(9.0), Some(TEXT_2), true),
        ),
        "TableofFigures" => (
            "table of figures".to_owned(),
            spaced(0, 0),
            SpanStyle::default(),
        ),
        /* Issue #1050 — what Insert Page Numbers uses: a tab stop in the
        middle and one at the right of Word's default text area. */
        "Header" | "Footer" => {
            let stop = |position_pt, kind| TabStop {
                position_pt,
                kind,
                leader: TabLeader::None,
            };
            (
                id.to_ascii_lowercase(),
                ParaProperties {
                    line_height: Some(LineHeight::Auto { twips: 240 }),
                    tab_stops: vec![stop(234.0, TabKind::Center), stop(468.0, TabKind::Right)],
                    ..spaced(0, 0)
                },
                SpanStyle::default(),
            )
        }
        _ => {
            let level = id.strip_prefix("Heading")?.parse::<u8>().ok()?;
            if !(1..=9).contains(&level) {
                return None;
            }
            heading(level)
        }
    };
    Some(ParagraphStyle {
        id: id.into(),
        based_on: Some(normal.into()),
        para,
        run,
        /* Enter in a header goes on in it. */
        next: (!matches!(id, "Header" | "Footer")).then(|| normal.into()),
        is_default: false,
        /* Issue #658 — Word's own definition carries its gallery
        metadata (uiPriority, qFormat): the style stays in the gallery
        where it was offered once it is materialized. */
        gallery: crate::style_gallery::builtin_gallery(&name),
        name,
        /* Issue #801 — `with_style_for` links it to its character half. */
        link: None,
    })
}

impl DocumentTree {
    /// Issue #785 — the paragraph style the built-in id `id` (what the
    /// style menu and the heading shortcuts send: `Heading1`, `Normal`)
    /// names in THIS document, with the tree that defines it:
    ///
    /// 1. `id` itself, when the table defines it;
    /// 2. else the style carrying Word's built-in NAME for it — Word stores
    ///    built-in names in English whatever the UI language, under a
    ///    localized id (`heading 1` as `berschrift1`), and a document's
    ///    default paragraph style answers to `Normal`;
    /// 3. else Word's built-in definition, materialized (module docs),
    ///    based on and followed by the document's default paragraph style
    ///    (`Normal`, `a`, `Standard`, …) — or a built-in `Normal`, which
    ///    becomes the default, when the table has none.
    ///
    /// An id Word has no built-in for comes back unchanged (and stays
    /// unknown to the table).
    pub fn with_style_for(&self, id: &str) -> (Self, String) {
        if self.styles.contains_key(id) {
            return (self.clone(), id.to_owned());
        }
        let cascade = StyleCascade::new(&self.styles);
        let existing_default = cascade.default_style().map(|s| s.id.clone());
        let normal = existing_default.clone().unwrap_or_else(|| "Normal".into());
        let Some(def) = builtin_paragraph_style(id, &normal) else {
            return (self.clone(), id.to_owned());
        };
        let named = |name: &str| {
            let mut ids: Vec<&String> = self
                .styles
                .values()
                .filter(|s| s.name.eq_ignore_ascii_case(name))
                .map(|s| &s.id)
                .collect();
            ids.sort();
            ids.first().map(|s| (*s).clone())
        };
        if let Some(found) = named(&def.name) {
            return (self.clone(), found);
        }
        if id == "Normal"
            && let Some(default) = existing_default
        {
            return (self.clone(), default);
        }
        let mut out = self.clone();
        /* No default and no `Normal`: the built-in `Normal` (formatting
        nothing, so no paragraph moves) becomes the default. A `Normal` the
        table defines without the default flag is left as it is. */
        if existing_default.is_none() && !out.styles.contains_key(&normal) {
            let mut normal_def = builtin_paragraph_style(&normal, &normal)
                .expect("Normal is a built-in paragraph style");
            normal_def.is_default = true;
            out.styles.insert(normal.clone(), normal_def);
        }
        if id != normal {
            out.styles.insert(id.into(), def);
            /* Issue #801 — Word defines a heading, the title and the
            subtitle as LINKED styles: applied to a few words they act
            through this half. */
            out.add_character_half(id);
        }
        out.styles_dirty = true;
        (out, id.to_owned())
    }
}
