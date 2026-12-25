//! Issue #847 — the Format Painter (and Ctrl+Alt+C / Ctrl+Alt+V): the
//! formatting of one place, carried to another.
//!
//! # What is copied ([`DocumentTree::copy_formatting`])
//!
//! The formatting of the selection's FIRST character (Word), and — when the
//! selection includes a paragraph ([`RangeTarget::includes_paragraph`], "If
//! you want to copy text and paragraph formatting, select an entire
//! paragraph, including the paragraph mark") — that paragraph's style, its
//! direct properties, its list and its mark. A bare caret copies the
//! formatting typing there would produce and its whole paragraph's (Word for
//! the web and Google Docs, measured 2026-12-24); a selected word copies its
//! letters' alone.
//!
//! Both halves come from ONE paragraph, the first one a reader sees selected:
//! an empty one gives its mark's formatting, not the next one's text, and one
//! whose end the selection only touches is passed over. Hidden text (issue
//! #857) is no source either, and what is painted shows, whatever hides its
//! source.
//!
//! # What painting does ([`DocumentTree::try_paste_formatting`])
//!
//! The target ends up LOOKING like the source, whatever style either
//! paragraph is in: [`CopiedText`] holds the source's effective look (every
//! cascade level folded), and each target gets the least direct formatting
//! that produces it over the target's own style ([`direct_formatting`]) — a
//! heading's words painted onto body text become large and blue; body text
//! painted onto a heading's words writes the bold off. A character style the
//! source names is applied as one (issue #801: by name; only what the style
//! does not give is direct). Everything the target had is replaced, its
//! highlight and its character style included.
//!
//! What clearing keeps (`clear_format`) painting keeps too: the target's
//! language, script direction and recorded revisions, the characters
//! objects are anchored on, the links and fields over the text, and the
//! direction of every paragraph.

use serde::{Deserialize, Serialize};

use crate::bounds_repair::{repair_para_props, repair_span_style_sizes};
use crate::clear_format::{paragraph_look_fragments, repainted_run};
use crate::text_ground::{AUTOMATIC, NO_COLOR};
use crate::{
    BlockPath, CharAdvanced, DocumentTree, LogicalPos, ParaProperties, Paragraph, RangeTarget,
    ReviewStamp, SpanStyle, StyleCascade, UnderlineStyle, VertAlign, mutate_format_in_top,
};

/// Issue #847 — what the Format Painter carries (module docs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
pub struct CopiedFormat {
    text: CopiedText,
    #[serde(skip_serializing_if = "Option::is_none")]
    paragraph: Option<Box<CopiedParagraph>>,
}

impl CopiedFormat {
    /// Does it carry paragraph formatting (a paragraph was copied whole, or
    /// from a bare caret), so that painting changes the paragraphs it touches?
    pub fn has_paragraph(&self) -> bool {
        self.paragraph.is_some()
    }

    /// Issue #999: hold every measure it carries to the bounds of the
    /// commands and readers (`bounds_repair`); how many values moved. For a
    /// format out of a snapshot: painting it passes no other door.
    pub fn repair_bounds(&mut self) -> u32 {
        let Self { text, paragraph } = self;
        let mut n = text.repair_bounds();
        if let Some(p) = paragraph.as_deref_mut() {
            let CopiedParagraph {
                style_id: _,
                props,
                mark,
            } = p;
            n += repair_para_props(props) + mark.repair_bounds();
        }
        n
    }
}

impl CopiedText {
    fn repair_bounds(&mut self) -> u32 {
        let Self { own, look } = self;
        repair_span_style_sizes(own) + repair_span_style_sizes(look)
    }
}

/// The formatting of one character (or paragraph mark).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
struct CopiedText {
    /// Its own run formatting: the character style it names, its direct
    /// formatting, the unmodeled look.
    own: SpanStyle,
    /// What it looks like: every level folded, the unset ones spelled
    /// ([`spelled`]).
    look: SpanStyle,
}

/// The paragraph half of a [`CopiedFormat`].
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Default)]
#[serde(default)]
struct CopiedParagraph {
    style_id: Option<String>,
    /// The direct properties, the paragraph's own list binding included;
    /// no attachment (`clear_format`'s kept children, a recorded change).
    props: ParaProperties,
    mark: CopiedText,
}

/// `style` with every formatting property spelled: a size and a font no
/// level names from `defaults` (what layout falls back to), an unset on/off
/// property as off, no underline, the baseline, the automatic colour, no
/// highlight. Only the formatting: no character style, language or unmodeled
/// child.
pub(crate) fn spelled(defaults: &SpanStyle, style: SpanStyle) -> SpanStyle {
    let mut s = style;
    s.font_size = s.font_size.or(defaults.font_size);
    s.font_size_cs = s.font_size_cs.or(defaults.font_size_cs);
    let bindings = s.font_bindings.as_deref();
    let latin_bound = bindings.is_some_and(|b| b.ascii.is_some() || b.h_ansi.is_some());
    let cs_bound = bindings.is_some_and(|b| b.cs.is_some());
    if !s.names_latin_family() && s.font_theme.is_none() && !latin_bound {
        s.font_family = defaults.font_family.clone();
    }
    if s.font_family_cs.is_none() && !cs_bound {
        s.font_family_cs = defaults.font_family_cs.clone();
    }
    for flag in [
        &mut s.bold,
        &mut s.bold_cs,
        &mut s.italic,
        &mut s.italic_cs,
        &mut s.strike,
        &mut s.caps,
        &mut s.small_caps,
        &mut s.vanish,
    ] {
        flag.get_or_insert(false);
    }
    s.advanced.spacing_twips.get_or_insert(0);
    s.advanced.scale_pct.get_or_insert(100);
    s.advanced.position_half_pt.get_or_insert(0);
    s.letters.spell_out();
    s.underline.get_or_insert(UnderlineStyle::None);
    s.vert_align.get_or_insert(VertAlign::Baseline);
    s.highlight.get_or_insert(NO_COLOR);
    if s.bg_pattern.is_none() {
        s.bg_color.get_or_insert(NO_COLOR);
    }
    if !s.says_color() {
        s.color = Some(AUTOMATIC);
    }
    s.char_style = None;
    s.lang = None;
    s.rtl = None;
    s.grab_bag = None;
    s.typography = s.typography.settable().spelled_out();
    s
}

/// The properties in which text that looks like `look` differs from text that
/// looks like `base`.
pub(crate) fn beyond(look: SpanStyle, base: &SpanStyle) -> SpanStyle {
    let own = SpanStyle::default();
    direct_formatting(&CopiedText { own, look }, base)
}

/// The direct formatting that makes text over `base` (what its paragraph
/// style and the source's character style give it) look like `source` (module
/// docs): the properties whose look differs.
fn direct_formatting(source: &CopiedText, base: &SpanStyle) -> SpanStyle {
    let CopiedText { own, look } = source;
    fn pick<T: PartialEq>(look: T, base: T, unset: T) -> T {
        if look == base { unset } else { look }
    }
    macro_rules! field {
        ($($name:ident).+) => {
            pick(look.$($name).+.clone(), base.$($name).+.clone(), None)
        };
    }
    /* One property each: a colour with its theme binding, a script's font
    with every slot that names it. */
    let color = |s: &SpanStyle| (s.color, s.color_theme.clone());
    let latin_font = |s: &SpanStyle| {
        let mut bindings = s.font_bindings.as_deref().cloned().unwrap_or_default();
        bindings.cs = None;
        (
            s.font_family.clone(),
            s.raw_font_family.clone(),
            s.font_theme.clone(),
            bindings,
        )
    };
    let cs_font = |s: &SpanStyle| {
        let binding = s.font_bindings.as_deref().and_then(|b| b.cs.clone());
        (s.font_family_cs.clone(), binding)
    };
    let shading = |s: &SpanStyle| (s.bg_color, s.bg_pattern.clone());
    let (rgb, color_theme) = pick(color(look), color(base), (None, None));
    let (bg_color, bg_pattern) = pick(shading(look), shading(base), (None, None));
    let (font_family, raw_font_family, font_theme, mut bindings) = pick(
        latin_font(look),
        latin_font(base),
        latin_font(&SpanStyle::default()),
    );
    let (font_family_cs, cs_binding) = pick(cs_font(look), cs_font(base), (None, None));
    bindings.cs = cs_binding;
    SpanStyle {
        font_size: field!(font_size),
        font_size_cs: field!(font_size_cs),
        color: rgb,
        color_theme,
        bold: field!(bold),
        bold_cs: field!(bold_cs),
        italic: field!(italic),
        italic_cs: field!(italic_cs),
        underline: field!(underline),
        strike: field!(strike),
        bg_color,
        bg_pattern,
        highlight: field!(highlight),
        font_family,
        raw_font_family,
        font_theme,
        font_bindings: (!bindings.is_empty()).then(|| Box::new(bindings)),
        font_family_cs,
        char_style: own.char_style.clone(),
        caps: field!(caps),
        small_caps: field!(small_caps),
        vert_align: field!(vert_align),
        vanish: field!(vanish),
        advanced: CharAdvanced {
            spacing_twips: field!(advanced.spacing_twips),
            scale_pct: field!(advanced.scale_pct),
            position_half_pt: field!(advanced.position_half_pt),
        },
        letters: look.letters.clone().beyond(&base.letters),
        grab_bag: own.grab_bag.clone(),
        typography: crate::Typography {
            kern_from_half_pt: field!(typography.kern_from_half_pt),
            ligatures: field!(typography.ligatures),
            ..own.typography
        },
        lang: None,
        rtl: None,
    }
}

/// Issue #1480 — the fonts and the sizes `own` says itself. A file without
/// styles is only assumed to have a font and a size
/// ([`DocumentTree::look_is_assumed`]): text painted in one says those its
/// source says, also where they are the assumed ones.
fn fonts_and_sizes(own: &SpanStyle) -> SpanStyle {
    let own = own.clone();
    SpanStyle {
        font_size: own.font_size,
        font_size_cs: own.font_size_cs,
        font_family: own.font_family,
        raw_font_family: own.raw_font_family,
        font_theme: own.font_theme,
        font_bindings: own.font_bindings,
        font_family_cs: own.font_family_cs,
        ..SpanStyle::default()
    }
}

impl DocumentTree {
    /// `own` (run formatting in the paragraph `para` at `path`) as the
    /// painter carries it: never hidden (module docs).
    fn copied_text(
        &self,
        path: &BlockPath,
        para: &Paragraph,
        own: SpanStyle,
        defaults: &SpanStyle,
    ) -> CopiedText {
        let look = self.resolve_text_style_at(path, para.style_id.as_deref(), Some(&own));
        /* Over nothing: the look without what belongs to the source's text
        (its language, its direction, its history). */
        let own = repainted_run(&SpanStyle::default(), &own);
        CopiedText {
            own: SpanStyle {
                vanish: None,
                ..own
            },
            look: SpanStyle {
                vanish: Some(false),
                ..spelled(defaults, look)
            },
        }
    }

    /// The paragraph `para` at `path` as the painter carries it.
    fn copied_paragraph(
        &self,
        path: &BlockPath,
        para: &Paragraph,
        defaults: &SpanStyle,
    ) -> Box<CopiedParagraph> {
        let mut props = para.direct_overrides.clone();
        props.change = None;
        props.list_item = para.direct_list_binding();
        let look = paragraph_look_fragments(&props.grab_bag);
        props.grab_bag = (!look.is_empty()).then(|| Box::new(crate::GrabBag { fragments: look }));
        let mark = para.mark_style.as_deref().cloned().unwrap_or_default();
        Box::new(CopiedParagraph {
            style_id: para.style_id.clone(),
            props,
            mark: self.copied_text(path, para, mark, defaults),
        })
    }

    /// Which of `targets` a reader takes the selection's look from: the first
    /// one with text of it they see selected, or whose empty line they see,
    /// else the first.
    pub(crate) fn first_seen(&self, targets: &[RangeTarget]) -> Option<usize> {
        let hidden = self.hidden_on_screen();
        let seen = |t: &RangeTarget| {
            self.paragraph_at_path(&t.path).is_some_and(|p| {
                let shown = hidden.visible_at(self, &t.path, p);
                !hidden.paragraph_at(self, &t.path, p)
                    && (shown.text.is_empty() || shown.to_visible(t.lo) < shown.to_visible(t.hi))
            })
        };
        let first = targets.iter().position(seen);
        first.or((!targets.is_empty()).then_some(0))
    }

    /// Issue #847 — the formatting of the selection `targets` (module docs):
    /// of its source paragraph's first selected character that shows and is
    /// no object, else of that paragraph's mark. `defaults`: what layout
    /// falls back to where no level says anything (the text size and font).
    /// `None` for a selection that reaches no paragraph.
    pub fn copy_formatting(
        &self,
        targets: &[RangeTarget],
        defaults: &SpanStyle,
    ) -> Option<CopiedFormat> {
        let hidden = self.hidden_on_screen();
        let from = &targets[self.first_seen(targets)?];
        let para = self.paragraph_at_path(&from.path)?;
        let mut skipped = para.object_extents();
        skipped.extend(hidden.visible_at(self, &from.path, para).hidden());
        let (lo, hi) = (para.snap_offset(from.lo), para.snap_offset(from.hi));
        let first = para
            .text
            .get(lo as usize..hi as usize)
            .unwrap_or_default()
            .char_indices()
            .map(|(i, _)| lo + i as u32)
            .find(|&at| !skipped.iter().any(|&(a, b)| a <= at && at < b));
        let own = first.map_or_else(
            || para.mark_style.as_deref().cloned().unwrap_or_default(),
            |at| para.style_at(at),
        );
        Some(CopiedFormat {
            text: self.copied_text(&from.path, para, own, defaults),
            paragraph: from
                .includes_paragraph(para)
                .then(|| self.copied_paragraph(&from.path, para, defaults)),
        })
    }

    /// Issue #847 — the formatting a bare caret at `at` copies: `own`, the
    /// run formatting typing there produces (the caller overlays armed
    /// formatting on [`Paragraph::typing_style_at`]), and its paragraph's.
    pub fn copy_caret_formatting(
        &self,
        at: &LogicalPos,
        own: SpanStyle,
        defaults: &SpanStyle,
    ) -> Option<CopiedFormat> {
        let para = self.paragraph_at_path(&at.path)?;
        Some(CopiedFormat {
            text: self.copied_text(&at.path, para, own, defaults),
            paragraph: Some(self.copied_paragraph(&at.path, para, defaults)),
        })
    }

    /// Issue #847 — paint `copied` onto `targets` (module docs): their
    /// covered characters and marks, and, when a paragraph was copied, every
    /// paragraph they touch. Recorded as `review` says. `None` when nothing
    /// changed.
    pub fn try_paste_formatting(
        &self,
        targets: &[RangeTarget],
        copied: &CopiedFormat,
        defaults: &SpanStyle,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        /* A built-in style this document no longer defines (its definition
        was undone, issue #785) is defined again; one it never had is the
        default style. */
        let (mut doc, style_id) = match copied.paragraph.as_deref().and_then(|p| p.style_id.clone())
        {
            Some(id) => {
                let (doc, id) = self.with_style_for(&id);
                let known = doc.styles.contains_key(&id);
                (doc, known.then_some(id))
            }
            None => (self.clone(), None),
        };
        /* The character styles the same way (issue #801). */
        let mut named = |text: &CopiedText| -> CopiedText {
            let mut text = text.clone();
            text.own.char_style = text.own.char_style.and_then(|id| {
                let (defined, id) = doc.with_char_style_for(&id);
                let known = defined.char_styles.contains_key(&id);
                doc = defined;
                known.then_some(id)
            });
            text
        };
        let text = named(&copied.text);
        let mark_text = copied.paragraph.as_deref().map(|p| named(&p.mark));
        let mark_text = mark_text.as_ref().unwrap_or(&text);
        let paths: Vec<BlockPath> = targets.iter().map(|t| t.path.clone()).collect();
        let cascade = doc.style_cascade();
        let assumed = doc.look_is_assumed();
        let mut blocks = doc.blocks.clone();
        let changed = mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let target = &targets[k];
            let mark = target.mark || (copied.has_paragraph() && target.includes_paragraph(para));
            if let Some(source) = copied.paragraph.as_deref() {
                paint_paragraph(para, source, style_id.as_deref(), &doc, &cascade);
            }
            /* What its paragraph style (painted above) and the character
            style give the text. */
            let run_base = doc.run_cascade_at(&target.path, para.style_id.as_deref());
            let direct = |text: &CopiedText| {
                let named = SpanStyle {
                    char_style: text.own.char_style.clone(),
                    ..SpanStyle::default()
                };
                let base = cascade.text_style(&run_base, Some(&named));
                let look = direct_formatting(text, &spelled(defaults, base));
                match assumed {
                    true => fonts_and_sizes(&text.own).merged_with(look),
                    false => look,
                }
            };
            let (lo, hi) = (para.snap_offset(target.lo), para.snap_offset(target.hi));
            if lo < hi {
                let look = direct(&text);
                let objects = para.unwritten_extents();
                let edges: Vec<u32> = objects.iter().flat_map(|&(a, b)| [a, b]).collect();
                *para = para.restyle_pieces(lo, hi, &edges, |at, style| {
                    if objects.iter().any(|&(a, b)| a <= at && at < b) {
                        style
                    } else {
                        repainted_run(&style, &look)
                    }
                });
                para.plain_formulas(lo, hi);
            }
            if mark {
                let look = repainted_run(&para.mark_look(), &direct(mark_text));
                para.mark_style = para.mark_from(look);
            }
        });
        changed.then(|| {
            /* A new style resets formatting outside the covered text too
            (`paint_paragraph`): then the whole paragraph is settled. */
            let whole: Vec<RangeTarget> = targets
                .iter()
                .map(|t| RangeTarget {
                    lo: 0,
                    hi: u32::MAX,
                    ..t.clone()
                })
                .collect();
            let settled = if copied.has_paragraph() {
                &whole
            } else {
                targets
            };
            doc.with_blocks(blocks)
                .settle_format_changes(self, settled, review)
                .with_list_markers_refreshed()
        })
    }
}

/// The paragraph half of [`DocumentTree::try_paste_formatting`]: `para`
/// takes the source's style (`style_id`: the id it resolved to) and direct
/// properties. A style it did not have resets the direct character formatting
/// most of its text carries, as applying the style does (issue #747).
fn paint_paragraph(
    para: &mut Paragraph,
    source: &CopiedParagraph,
    style_id: Option<&str>,
    doc: &DocumentTree,
    cascade: &StyleCascade<'_>,
) {
    let applied = |id: Option<&str>| cascade.applied_style(id).map(|s| s.id.as_str());
    /* The same style, spelled another way (`Normal` or nothing), stays as
    the paragraph spells it. */
    let style_id = if applied(style_id) == applied(para.style_id.as_deref()) {
        para.style_id.clone()
    } else {
        *para = para.reset_direct_formatting_for_style();
        style_id.map(str::to_owned)
    };
    let mut props = source.props.clone();
    /* A list this document no longer has (it was undone) is no list. */
    if props
        .list_item
        .and_then(|li| li.num_id)
        .is_some_and(|id| id != 0 && !doc.numbering.num_instances.contains_key(&id))
    {
        props.list_item = None;
    }
    para.restate_properties(cascade, &doc.style_defaults, style_id, props);
}
