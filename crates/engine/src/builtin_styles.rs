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
//! `Title` 28 pt, condensed by 0.5 pt; `Subtitle` 14 pt `#595959`; and, read
//! off a file it saved (issue #1016, 2026-12-24), `No Spacing`, `List
//! Paragraph`, `Quote` and `Intense Quote` (the desktop program's template
//! gives the last one two rules and `No Spacing` single lines). Their colours
//! are places of the theme, and headings and titles name its heading fonts
//! (issue #795); a document without a theme gets Office's colours and keeps the
//! body font ([`settle`]). A style the table already defines is never touched. Each comes
//! with its linked character half (`Heading1Char`, issue #801,
//! [`crate::char_styles`]).

use crate::{
    Alignment, DocumentTheme, DocumentTree, FontBinding, Indent, LineHeight, PageGeometry,
    ParaProperties, Paragraph, ParagraphStyle, RunFontBindings, SpanStyle, StyleCascade, TabKind,
    TabLeader, TabStop, ThemeColorRef,
};

/// Word's built-in paragraph-style ids a style menu offers before a
/// document defines them. [`builtin_paragraph_style`] also knows the ones
/// only a command of their own brings in (`Caption`, `TableofFigures`,
/// `TOC1`–`TOC9`, `Header`, `Footer`, `FootnoteText`, `EndnoteText`).
pub const BUILTIN_PARAGRAPH_STYLES: [&str; 16] = [
    "Normal",
    "NoSpacing",
    "Title",
    "Subtitle",
    "Heading1",
    "Heading2",
    "Heading3",
    "Heading4",
    "Heading5",
    "Heading6",
    "Heading7",
    "Heading8",
    "Heading9",
    "Quote",
    "IntenseQuote",
    LIST_PARAGRAPH,
];

/// The style Word puts a `Normal` paragraph in when it becomes a list item
/// ([`DocumentTree::toggle_list_on_range_joining`]).
pub const LIST_PARAGRAPH: &str = "ListParagraph";

/// A colour of Word's definitions: a place of the theme (`w:themeColor`, with
/// its tint or shade), and what it is in Office's own theme.
#[derive(Clone, Copy)]
pub(crate) struct Tone {
    slot: &'static str,
    tint: Option<&'static str>,
    shade: Option<&'static str>,
    office: [u8; 3],
}

impl Tone {
    const fn grey(tint: &'static str, level: u8) -> Self {
        Self {
            slot: "text1",
            tint: Some(tint),
            shade: None,
            office: [level; 3],
        }
    }

    /// `run` in this colour.
    pub(crate) fn on(self, run: SpanStyle) -> SpanStyle {
        let [r, g, b] = self.office;
        SpanStyle {
            color: Some([r, g, b, 0xFF]),
            color_theme: Some(Box::new(ThemeColorRef {
                color: self.slot.into(),
                tint: self.tint.map(Into::into),
                shade: self.shade.map(Into::into),
            })),
            ..run
        }
    }
}

pub(crate) const ACCENT: Tone = Tone {
    slot: "accent1",
    tint: None,
    shade: Some("BF"),
    office: [0x0F, 0x47, 0x61],
};
const GREY_MID: Tone = Tone::grey("A6", 0x59);
const GREY_DARK: Tone = Tone::grey("D8", 0x27);
pub(crate) const GREY_QUOTE: Tone = Tone::grey("BF", 0x40);
pub(crate) const GREY_REFERENCE: Tone = Tone::grey("A5", 0x5A);
const TEXT_2: Tone = Tone {
    slot: "text2",
    tint: None,
    shade: None,
    office: [0x0E, 0x28, 0x41],
};

/// `run` in the theme's heading fonts. Word gives the `latin` one to the title
/// and the first two headings only (measured in Word for the web, 2026-12-24):
/// from the third heading on, Latin text stays in the body font.
fn in_heading_fonts(run: SpanStyle, latin: bool) -> SpanStyle {
    let bound = |font: &str| Some(FontBinding::Theme(font.into()));
    let latin = || latin.then(|| "majorHAnsi".to_owned());
    SpanStyle {
        font_theme: latin(),
        font_bindings: Some(Box::new(RunFontBindings {
            ascii: latin().map(FontBinding::Theme),
            h_ansi: latin().map(FontBinding::Theme),
            east_asia: bound("majorEastAsia"),
            cs: bound("majorBidi"),
            ..RunFontBindings::default()
        })),
        ..run
    }
}

/// What the run formatting of one of Word's definitions says in a document
/// with `theme` (issue #795): beside each reference the colour that theme
/// gives, for a reader without theme support. A document without a theme has
/// nothing to refer to: Office's colours, and no fonts. (A link's colour stays
/// a reference, #846.)
pub(crate) fn settle(run: &mut SpanStyle, theme: Option<&DocumentTheme>) {
    run.color = run.resolve_color(theme);
    if theme.is_none() {
        run.font_bindings = None;
        run.font_theme = None;
        run.color_theme = run.color_theme.take().filter(|c| c.color == "hyperlink");
    }
}

fn run(size_pt: Option<f32>, tone: Option<Tone>, italic: bool) -> SpanStyle {
    let plain = SpanStyle {
        font_size: size_pt,
        font_size_cs: size_pt,
        italic: italic.then_some(true),
        italic_cs: italic.then_some(true),
        ..Default::default()
    };
    match tone {
        Some(tone) => tone.on(plain),
        None => plain,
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

/// `Quote` and `Intense Quote`: centred between two gaps.
fn quoted(before_twips: i32, after_twips: Option<i32>, side_twips: i32) -> ParaProperties {
    let mut p = ParaProperties {
        alignment: Some(Alignment::Center),
        ..Default::default()
    };
    p.set_space_before(before_twips);
    if let Some(after) = after_twips {
        p.set_space_after(after);
    }
    p.indent.start_twips = side_twips;
    p.indent.end_twips = side_twips;
    p
}

/// The tab stops of "Header" and "Footer": the middle and the end of the text
/// of this paper, upright and with margins of an inch. 4680 and 9360 twips on
/// Letter, 4513 and 9026 on A4.
///
/// Word for the web writes those for Letter on A4 too (measured), but its new
/// header is a table of three cells and does not use them. Ours has no table:
/// with them its middle part stands 3 mm to the side, and Word sets the right
/// one into the margin.
fn band_stops(page: &PageGeometry) -> Vec<TabStop> {
    let stop = |position_pt, kind| TabStop {
        position_pt,
        kind,
        leader: TabLeader::None,
    };
    let text_pt = (page.width.min(page.height) - 144.0).max(144.0);
    vec![
        stop(text_pt / 2.0, TabKind::Center),
        stop(text_pt, TabKind::Right),
    ]
}

/// The level a contents style (`TOC1`–`TOC9`) is for.
fn toc_level(id: &str) -> Option<u8> {
    let level = id.strip_prefix("TOC")?.parse::<u8>().ok()?;
    (1..=9).contains(&level).then_some(level)
}

/// Word's built-in definition of the paragraph style `id`, based on and
/// followed by the default paragraph style `normal` (`None` for an id
/// Word has no built-in for). `Normal` itself formats nothing (the
/// document defaults do); `No Spacing` stands on its own, and neither it
/// nor `List Paragraph` names a next style: Enter stays in them.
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
            in_heading_fonts(run(size, Some(color), italic), level <= 2),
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
        "NoSpacing" => ("No Spacing".to_owned(), spaced(0, 0), SpanStyle::default()),
        LIST_PARAGRAPH => (
            "List Paragraph".to_owned(),
            ParaProperties {
                contextual_spacing: Some(true),
                indent: Indent {
                    start_twips: 720,
                    ..Default::default()
                },
                ..Default::default()
            },
            SpanStyle::default(),
        ),
        "Quote" => (
            "Quote".to_owned(),
            quoted(160, None, 0),
            run(None, Some(GREY_QUOTE), true),
        ),
        "IntenseQuote" => (
            "Intense Quote".to_owned(),
            quoted(360, Some(360), 864),
            run(None, Some(ACCENT), true),
        ),
        "Title" => (
            "Title".to_owned(),
            ParaProperties {
                line_height: Some(LineHeight::Auto { twips: 240 }),
                contextual_spacing: Some(true),
                ..spaced(0, 80)
            },
            SpanStyle {
                /* Issue #855 — condensed by half a point, as Word's. */
                advanced: crate::CharAdvanced {
                    spacing_twips: Some(-10),
                    ..Default::default()
                },
                ..in_heading_fonts(run(Some(28.0), None, false), true)
            },
        ),
        "Subtitle" => (
            "Subtitle".to_owned(),
            /* No gaps of its own: the document's defaults decide. */
            ParaProperties::default(),
            in_heading_fonts(run(Some(14.0), Some(GREY_MID), false), false),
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
        /* Issue #146 — the entries of a table of contents. How far a level
        steps in, [`DocumentTree::with_style_for`] knows. */
        _ if toc_level(id).is_some() => (
            format!("toc {}", toc_level(id).unwrap_or(1)),
            spaced(0, 100),
            SpanStyle::default(),
        ),
        /* Issue #1050 — what Insert Page Numbers uses. Its tab stops depend
        on the paper, [`DocumentTree::with_style_for`] knows it. */
        "Header" | "Footer" => (
            id.to_ascii_lowercase(),
            ParaProperties {
                line_height: Some(LineHeight::Auto { twips: 240 }),
                tab_stops: band_stops(&PageGeometry::letter()),
                ..spaced(0, 0)
            },
            SpanStyle::default(),
        ),
        /* Issue #1069 — the text of a note: 10 pt, single lines, no gap. */
        "FootnoteText" | "EndnoteText" => (
            if id == "FootnoteText" {
                "footnote text".to_owned()
            } else {
                "endnote text".to_owned()
            },
            ParaProperties {
                line_height: Some(LineHeight::Auto { twips: 240 }),
                ..spaced(0, 0)
            },
            run(Some(10.0), None, false),
        ),
        _ => {
            let level = id.strip_prefix("Heading")?.parse::<u8>().ok()?;
            if !(1..=9).contains(&level) {
                return None;
            }
            heading(level)
        }
    };
    let alone = id == "NoSpacing";
    let stays = alone
        || matches!(
            id,
            LIST_PARAGRAPH | "Header" | "Footer" | "FootnoteText" | "EndnoteText"
        );
    Some(ParagraphStyle {
        id: id.into(),
        based_on: (!alone).then(|| normal.into()),
        para,
        run,
        /* Enter in a header or a note goes on in it. */
        next: (!stays).then(|| normal.into()),
        is_default: false,
        /* Issue #658 — Word's own definition carries its gallery
        metadata (uiPriority, qFormat): the style stays in the gallery
        where it was offered once it is materialized. */
        gallery: crate::style_gallery::builtin_gallery(&name),
        name,
        /* Issue #801 — `with_style_for` links it to its character half. */
        link: None,
        source_xml: None,
    })
}

impl DocumentTree {
    /// Issue #1069 — the empty paragraph a new header, footer or note opens
    /// with: in Word's style for it (`id`, a built-in one), or in the document's
    /// own of that name; and this document with that style.
    pub fn with_paragraph_styled(&self, id: &str) -> (Self, Paragraph) {
        let (doc, style) = self.with_style_for(id);
        let paragraph = doc.new_paragraph_in_style(Some(style));
        (doc, paragraph)
    }

    /// Word's definition of the paragraph style `id` as THIS document gets it
    /// ([`builtin_paragraph_style`], [`settle`]).
    pub(crate) fn builtin_style(&self, id: &str, normal: &str) -> Option<ParagraphStyle> {
        let mut def = builtin_paragraph_style(id, normal)?;
        settle(&mut def.run, self.theme.as_deref());
        Some(def)
    }

    /// The style of this document that the id `id` (a built-in's: `Heading1`,
    /// `Normal`) names: `id` itself, when the table defines it, else the
    /// style carrying Word's built-in NAME for it — Word stores built-in
    /// names in English whatever the UI language, under a localized id
    /// (`heading 1` as `berschrift1`), and a document's default paragraph
    /// style answers to `Normal` whatever it is called.
    pub(crate) fn style_answering_to(&self, id: &str) -> Option<&str> {
        if let Some((own, _)) = self.styles.get_key_value(id) {
            return Some(own);
        }
        let name = builtin_paragraph_style(id, "Normal")?.name;
        let named = self.styles.values();
        let named = named.filter(|s| s.name.eq_ignore_ascii_case(&name));
        if let Some(found) = named.map(|s| s.id.as_str()).min() {
            return Some(found);
        }
        let default = StyleCascade::new(&self.styles).default_style();
        default.filter(|_| id == "Normal").map(|s| s.id.as_str())
    }

    /// Issue #785 — the paragraph style the built-in id `id` (what the
    /// style menu and the heading shortcuts send) names in THIS document,
    /// with the tree that defines it: [`Self::style_answering_to`] it, else
    /// Word's built-in definition, materialized (module docs), based on and
    /// followed by the document's default paragraph style (`Normal`, `a`,
    /// `Standard`, …) — or a built-in `Normal`, which becomes the default,
    /// when the table has none.
    ///
    /// An id Word has no built-in for comes back unchanged (and stays
    /// unknown to the table).
    pub fn with_style_for(&self, id: &str) -> (Self, String) {
        if let Some(own) = self.style_answering_to(id) {
            return (self.clone(), own.to_owned());
        }
        let cascade = StyleCascade::new(&self.styles);
        let existing_default = cascade.default_style().map(|s| s.id.clone());
        let normal = existing_default.clone().unwrap_or_else(|| "Normal".into());
        let Some(mut def) = self.builtin_style(id, &normal) else {
            return (self.clone(), id.to_owned());
        };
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
            /* A level of a table of contents steps in by the size of the
            body text: 220 twips at 11 pt, 240 at 12. */
            if let Some(level) = toc_level(id) {
                let body = out.resolve_text_style(Some(&normal), None).font_size;
                let step = body.unwrap_or(crate::word_defaults::NEW_SIZE_PT) * 20.0;
                def.para.indent.start_twips = i32::from(level - 1) * step.round() as i32;
            }
            if matches!(id, "Header" | "Footer") {
                def.para.tab_stops = band_stops(&self.body_section.geometry);
            }
            out.styles.insert(id.into(), def);
            /* Issue #801 — Word defines a heading, the title, the subtitle
            and the quotes as LINKED styles: applied to a few words they act
            through this half. A style that formats no text has none. */
            if out.styles[id].run != SpanStyle::default() {
                out.add_character_half(id);
            }
        }
        out.styles_dirty = true;
        (out, id.to_owned())
    }
}
