//! Issues #861 / #790 — no character of ordinary text leaves an empty gap.
//!
//! `paragraph::shape_stretch` shapes a text piece in the ONE face its
//! script, family and style resolve to. A character that face does not map
//! comes back as glyph 0 (`.notdef`), which no painter draws: the text was
//! stored and saved, and looked lost. [`fill_gaps`] runs over every shaped
//! piece that holds such a glyph and gives the characters something to be
//! seen by. It runs INSIDE `shape_stretch`, so the line builder and the
//! width probe (which share it, issue #701) cannot disagree about it.
//!
//! The unit is the GRAPHEME CLUSTER, never a single character: an emoji
//! sequence or a letter with its marks is one thing to the reader, one
//! caret stop and one Backspace, so ONE face draws it here too. For each
//! cluster holding a gap, the first of these that applies:
//!
//! 1. **Another loaded face has all of it** (#790): the cluster moves there,
//!    base and marks together: to the font the run names, where another one
//!    stands in for its letters only (#1489: the `%` behind an Arabic word is
//!    that of the numbers), else through the stack's one walk
//!    ([`FontStack::resolve_cluster`], the closest weight / slant).
//!    Neighbouring clusters that move to the same face shape as one buffer
//!    with the text around it as context, so Arabic letters keep their
//!    joining forms across both seams. The letters that stay were shaped
//!    beside the missing one and joined by its character, not its glyph:
//!    they already have the right forms.
//! 2. **Its base is drawn, a mark is not**: the base stays (in the piece's
//!    own face, else in the first that has it) and only the rest is filled
//!    in after it, as below.
//! 3. **Nothing draws it**: the visible stand-in ([`UNKNOWN_SYMBOL`], `□` —
//!    the rule symbols (#357), symbol-font codes and list markers (#730)
//!    follow), one per cluster, at the run's size.
//!
//! A cluster meant as a colour EMOJI ([`text_pipeline::emoji_presentation`])
//! asks before all of that, also when the piece's face does draw it (a text
//! face has a plain `⌚`): a loaded colour face with all of it draws it
//! ([`FontStack::resolve_color_cluster`], issue #861). Without one it is
//! named for the shell and drawn by the rules above until the face arrives; a
//! sequence whose parts are all there is shown as those ([`emoji_parts`]).
//!
//! What stays exactly as it was:
//!
//! * the TEXT: every glyph keeps its cluster's source bytes, so carets,
//!   Backspace, the clipboard, the a11y tree, the saved file and PDF text
//!   extraction (`format_pdf::text_map` sees a glyph that does not spell
//!   its cluster and writes the `/ActualText`) all have the real character;
//! * the LINE PITCH and the caret: [`Resolved::metrics_id`] names the face
//!   the text was resolved to, or the one Word takes for such a sign
//!   ([`SIGNS`]), so no line changes its height when a face arrives while
//!   the document is open;
//! * a character that is not meant to be seen
//!   ([`text_pipeline::needs_glyph`]): it keeps its glyph 0;
//! * a piece with no gap and no emoji, glyph for glyph — the nominal path
//!   never enters this module.

use crate::missing_text::{note_emoji, note_partial, note_style, note_text};
use crate::paragraph::{shown_capital, transform_for_shape};
use engine::run_content::UNKNOWN_SYMBOL;
use std::borrow::Cow;
use std::ops::Range;
use text_pipeline::{
    FontStack, LanguageForms, LoadedFont, Resolved, ShapeContext, ShapedGlyph, ShapingDirection,
    Synthesis, emoji_presentation, grapheme_boundaries, may_hold_emoji, needs_glyph, shape_text,
    shape_text_in_context,
};

/// Issue #1288 — the font Word draws a sign or a picture ([`is_sign`]) in that
/// the text's own font does not have. Its lines are higher than most.
pub(crate) const SIGNS: &str = "Segoe UI Symbol";

/// Whether `c` is one of the miscellaneous symbols, the dingbats or the
/// pictures. Boxes, arrows and mathematical signs Word takes from fonts whose
/// lines are no higher than the text's (measured: `kinds-more` of
/// `tools/layout-compare/make_probes.py`).
fn is_sign(c: char) -> bool {
    matches!(u32::from(c), 0x2600..=0x27BF | 0x1F000..=0x1FAFF)
}

/// A share of a shaped text piece that ONE face draws.
pub(crate) struct ShapedText<'f> {
    pub(crate) resolved: Resolved<'f>,
    /// Paragraph-absolute bytes.
    pub(crate) range: Range<u32>,
    /// Visual order; `cluster` is relative to `range.start`.
    pub(crate) glyphs: Vec<ShapedGlyph>,
}

/// The piece a [`ShapedText`] was shaped from.
pub(crate) struct GapContext<'f, 's> {
    pub(crate) fonts: &'f FontStack,
    /// The shaped stretch, and the paragraph byte it starts at.
    pub(crate) stretch: &'s str,
    pub(crate) abs: u32,
    pub(crate) px_size: f32,
    pub(crate) direction: ShapingDirection,
    /// The weight / slant the run asks for.
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    /// `<w:caps/>`: the glyphs are those of the upper-cased text.
    pub(crate) caps: bool,
    /// Spaced letters: no ligature ([`crate::char_fx::stands_apart`]).
    pub(crate) apart: bool,
    /// Its pairs are not kerned ([`crate::char_fx::unkerned`]).
    pub(crate) unkerned: bool,
    /// What it asks of its font ([`crate::char_fx::features`]).
    pub(crate) features: Vec<([u8; 4], bool)>,
    /// Whose letters it is set in (issue #1454).
    pub(crate) language: Option<LanguageForms>,
    /// The font the run names, as it draws signs without letters beside them.
    pub(crate) named: Option<Resolved<'f>>,
    /// Issue #858 — of words inside a formula: the formula's own face. It is
    /// asked before the stack, whose walk leaves such a face out.
    pub(crate) formula: Option<Resolved<'f>>,
    /// Whether the shell is told what nothing draws. Not while the face for
    /// formulas is on its way: it may have the character.
    pub(crate) name_missing: bool,
}

/// Whether [`fill_gaps`] has anything to look at in `source`: some glyph is
/// `.notdef`, or there may be an emoji.
pub(crate) fn needs_filling(source: &str, glyphs: &[ShapedGlyph]) -> bool {
    has_gap(glyphs) || may_hold_emoji(source)
}

fn has_gap(glyphs: &[ShapedGlyph]) -> bool {
    glyphs.iter().any(|g| g.glyph_id == 0)
}

/// Cut `text` where its face draws nothing for a character that is meant to
/// be seen, and at every emoji, and give those clusters a glyph (module
/// docs). Logical order; the ranges partition `text.range`. `text` itself
/// comes back when nothing visible is missing.
pub(crate) fn fill_gaps<'f>(ctx: &GapContext<'f, '_>, text: ShapedText<'f>) -> Vec<ShapedText<'f>> {
    fill(ctx, text, true)
}

/// [`fill_gaps`]; without `emoji`, of a buffer whose face was chosen for it.
fn fill<'f>(
    ctx: &GapContext<'f, '_>,
    mut text: ShapedText<'f>,
    emoji: bool,
) -> Vec<ShapedText<'f>> {
    let source =
        &ctx.stretch[(text.range.start - ctx.abs) as usize..(text.range.end - ctx.abs) as usize];
    let gaps = find_gaps(source, &text.glyphs, emoji && may_hold_emoji(source), |c| {
        draws(text.resolved.face, c, ctx.caps.then_some(ctx.language))
    });
    if gaps.is_empty() {
        return vec![text];
    }
    let mut parts = plan(ctx, text.resolved.face, source, &gaps);
    /* The `.notdef`s of a cluster whose base stays go: something is drawn
    after it. With no stand-in in any face there is nothing to draw, and the
    cluster keeps what the shaper answered. */
    let stand_in = parts
        .iter()
        .any(|p| matches!(p.painter, Painter::StandIn))
        .then(|| StandIn::of(ctx.fonts, &text.resolved, ctx.px_size))
        .flatten();
    if stand_in.is_none() {
        for part in &mut parts {
            if matches!(part.painter, Painter::StandIn) {
                part.painter = Painter::Own;
            }
        }
    } else {
        let filled = |at: usize| {
            let k = gaps.partition_point(|g| g.cluster.end <= at);
            gaps.get(k).is_some_and(|g| g.cluster.start <= at)
        };
        text.glyphs
            .retain(|g| g.glyph_id != 0 || !filled(g.cluster as usize));
    }

    /* The piece's own glyphs by part, still in visual order. */
    let mut own: Vec<Vec<ShapedGlyph>> = parts.iter().map(|_| Vec::new()).collect();
    for g in std::mem::take(&mut text.glyphs) {
        let k = parts
            .partition_point(|p| p.range.end <= g.cluster as usize)
            .min(parts.len() - 1);
        own[k].push(g);
    }

    let borrowed_metrics = Some(text.resolved.metrics_id.unwrap_or(text.resolved.id));
    let mut out: Vec<ShapedText<'f>> = Vec::new();
    let mut i = 0;
    while i < parts.len() {
        let mut j = i + 1;
        while j < parts.len() && parts[i].painter.shares_buffer_with(&parts[j].painter) {
            j += 1;
        }
        let bytes = parts[i].range.start..parts[j - 1].range.end;
        let metrics_id = match source[bytes.clone()].contains(is_sign) {
            true => Some(SIGNS),
            false => borrowed_metrics,
        };
        let range = text.range.start + bytes.start as u32..text.range.start + bytes.end as u32;
        let shaped = match &parts[i].painter {
            Painter::Own => {
                let mut glyphs = std::mem::take(&mut own[i]);
                for g in &mut glyphs {
                    g.cluster -= bytes.start as u32;
                }
                /* The letters in front were drawn in sight of the first. */
                let first = glyphs.iter().map(|g| g.cluster).min();
                let first = |g: &&mut ShapedGlyph| i > 0 && Some(g.cluster) == first;
                let apart = glyphs.iter_mut().filter(first);
                apart.for_each(ShapedGlyph::no_clean_cut);
                vec![ShapedText {
                    resolved: text.resolved,
                    range,
                    glyphs,
                }]
            }
            Painter::Face(face) => {
                let resolved = Resolved {
                    metrics_id,
                    ..*face
                };
                let glyphs = ctx.shape(face.face, &range);
                let shaped = ShapedText {
                    resolved,
                    range,
                    glyphs,
                };
                /* A face taken for a cluster's base only: its marks. */
                if has_gap(&shaped.glyphs) {
                    fill(ctx, shaped, false)
                } else {
                    vec![shaped]
                }
            }
            Painter::StandIn => stand_in
                .iter()
                .map(|s| {
                    let mut glyphs: Vec<ShapedGlyph> = parts[i..j]
                        .iter()
                        .map(|p| s.glyph_at((p.range.start - bytes.start) as u32))
                        .collect();
                    if matches!(ctx.direction, ShapingDirection::Rtl) {
                        glyphs.reverse();
                    }
                    ShapedText {
                        resolved: Resolved {
                            metrics_id,
                            ..s.resolved
                        },
                        range: range.clone(),
                        glyphs,
                    }
                })
                .collect(),
        };
        for unit in shaped {
            match out.last_mut() {
                /* Bytes whose glyph a neighbour's cluster took. */
                Some(prev) if unit.glyphs.is_empty() => prev.range.end = unit.range.end,
                _ => out.push(unit),
            }
        }
        i = j;
    }
    out
}

impl<'f> GapContext<'f, '_> {
    /// `face` serves this text only while no other does. The face for
    /// formulas is at home in one.
    fn stands_in(&self, face: &Resolved) -> bool {
        face.face.is_last_resort() && self.formula.is_none_or(|own| own.id != face.id)
    }

    /// Another face with all of `cluster`, which `own`, the text's, lacks.
    fn resolve(&self, own: &LoadedFont, cluster: &str) -> Option<Resolved<'f>> {
        let has = |f: &Resolved| cluster.chars().all(|c| !needs_glyph(c) || f.face.covers(c));
        self.formula.filter(has).or_else(|| {
            /* Issue #1306 — a document brings only the letters it uses: the
            shell may have the whole font. */
            note_partial(own);
            let walk = || (self.fonts).resolve_cluster_for(own, cluster, self.bold, self.italic);
            let face = self.named.filter(has).or_else(walk)?;
            /* What its own family lacks, the text's own face has told. */
            let fonts = self.fonts;
            if fonts.regular_face(own.id()) != fonts.regular_face(face.id) {
                note_style(self.fonts, &face, self.bold, self.italic);
            }
            Some(face)
        })
    }

    /// Shape paragraph bytes `range` in `face` as one buffer, the stretch
    /// around it as context; clusters are SOURCE bytes relative to
    /// `range.start`.
    fn shape(&self, face: &LoadedFont, range: &Range<u32>) -> Vec<ShapedGlyph> {
        let (lo, hi) = (
            (range.start - self.abs) as usize,
            (range.end - self.abs) as usize,
        );
        let raw = &self.stretch[lo..hi];
        let (text, map) = transform_for_shape(raw, self.caps, self.language, false);
        let whole = 0..text.len() as u32;
        let all_if = |on: bool| {
            if on {
                std::slice::from_ref(&whole)
            } else {
                &[]
            }
        };
        let of_all = |&(tag, on): &([u8; 4], bool)| (whole.clone(), tag, on);
        let features: Vec<_> = self.features.iter().map(of_all).collect();
        let context = ShapeContext {
            pre: &self.stretch[..lo],
            post: &self.stretch[hi..],
            mark_clusters: false,
            no_ligatures: all_if(self.apart),
            no_kerning: all_if(self.unkerned),
            features: &features,
            language: self.language,
        };
        let shaped = shape_text_in_context(face, &text, self.direction, self.px_size, context);
        let mut glyphs = shaped.glyphs;
        /* Which text goes to which face depends on all of it. */
        glyphs.iter_mut().for_each(ShapedGlyph::no_clean_cut);
        if let Some(map) = map {
            for g in &mut glyphs {
                g.cluster = map
                    .get(g.cluster as usize)
                    .copied()
                    .unwrap_or(raw.len() as u32);
            }
        }
        glyphs
    }

    /// `text` as it is shaped: its capitals under `<w:caps/>`.
    fn shaped_form<'t>(&self, text: &'t str) -> Cow<'t, str> {
        transform_for_shape(text, self.caps, self.language, false).0
    }
}

/// `true` when `face` draws `c`, or its capital in text of the language `caps`
/// that is shown in capitals.
fn draws(face: &LoadedFont, c: char, caps: Option<Option<LanguageForms>>) -> bool {
    match caps {
        Some(language) => shown_capital(c, language).all(|u| !needs_glyph(u) || face.covers(u)),
        None => face.covers(c),
    }
}

/// One grapheme cluster holding a character its face does not draw, or an
/// emoji.
struct Gap {
    /// Bytes of the piece.
    cluster: Range<usize>,
    /// The end of what the face does draw of it: `cluster.start` when the
    /// base itself is missing, `cluster.end` when nothing is.
    drawn_end: usize,
    /// Meant as a colour emoji.
    emoji: bool,
}

/// The gaps of a shaped piece, ascending: the grapheme clusters of `source`
/// that overlap a shaped cluster holding a `.notdef` AND have a character
/// that is meant to be seen and `draws` denies; with `emoji`, every emoji
/// too.
fn find_gaps(
    source: &str,
    glyphs: &[ShapedGlyph],
    emoji: bool,
    draws: impl Fn(char) -> bool,
) -> Vec<Gap> {
    /* The shaped clusters that came back with a `.notdef`, as bytes. */
    let mut starts: Vec<usize> = glyphs.iter().map(|g| g.cluster as usize).collect();
    starts.sort_unstable();
    starts.dedup();
    let mut hits: Vec<Range<usize>> = glyphs
        .iter()
        .filter(|g| g.glyph_id == 0)
        .map(|g| {
            let at = g.cluster as usize;
            let next = starts.partition_point(|&s| s <= at);
            at..starts.get(next).copied().unwrap_or(source.len())
        })
        .collect();
    hits.sort_unstable_by_key(|r| r.start);
    hits.dedup();

    let mut gaps = Vec::new();
    let mut hit = 0;
    let bounds: Vec<usize> = grapheme_boundaries(source).collect();
    for w in bounds.windows(2) {
        let (start, end) = (w[0], w[1]);
        while hits.get(hit).is_some_and(|r| r.end <= start) {
            hit += 1;
        }
        let emoji = emoji && emoji_presentation(&source[start..end]);
        let holed = hits.get(hit).is_some_and(|r| r.start < end);
        if !holed && !emoji {
            continue;
        }
        let missing = source[start..end]
            .char_indices()
            .find(|&(_, c)| needs_glyph(c) && !draws(c));
        let drawn_end = match missing {
            Some((at, _)) if source[start..start + at].chars().any(needs_glyph) => start + at,
            Some(_) => start,
            None if emoji => end,
            None => continue,
        };
        gaps.push(Gap {
            cluster: start..end,
            drawn_end,
            emoji,
        });
    }
    gaps
}

/// Who draws a part of the piece.
enum Painter<'f> {
    /// The face the piece was shaped in.
    Own,
    /// Another loaded face that has the text.
    Face(Resolved<'f>),
    /// No loaded face: ONE visible stand-in.
    StandIn,
}

impl Painter<'_> {
    /// Whether the part after this one is shaped together with it.
    fn shares_buffer_with(&self, next: &Self) -> bool {
        match (self, next) {
            (Painter::Face(a), Painter::Face(b)) => a.id == b.id,
            (Painter::StandIn, Painter::StandIn) => true,
            _ => false,
        }
    }
}

struct Part<'f> {
    /// Bytes of the piece.
    range: Range<usize>,
    painter: Painter<'f>,
}

/// The emoji a joined sequence is made of, each with the colour face that has
/// it: what is shown for a sequence no face knows, and until the part of the
/// emoji face that does is loaded (issue #908). Nothing when one of them has
/// no such face.
fn emoji_parts<'f>(fonts: &'f FontStack, sequence: &str) -> Vec<(Range<usize>, Resolved<'f>)> {
    const JOINER: char = '\u{200D}';
    if !sequence.contains(JOINER) {
        return Vec::new();
    }
    let mut at = 0;
    let parts = sequence.split_inclusive(JOINER).map(|part| {
        let range = at..at + part.len();
        at = range.end;
        Some((range, fonts.resolve_color_cluster(part)?))
    });
    parts.collect::<Option<_>>().unwrap_or_default()
}

/// Cut `source` at its `gaps` and choose who draws each (module docs). The
/// parts are consecutive and cover the piece; two `Own` parts never touch.
fn plan<'f>(
    ctx: &GapContext<'f, '_>,
    own: &LoadedFont,
    source: &str,
    gaps: &[Gap],
) -> Vec<Part<'f>> {
    let mut parts: Vec<Part<'f>> = Vec::new();
    let mut own_from = 0;
    let mut cut = |own_from: &mut usize, range: Range<usize>, painter: Painter<'f>| {
        if *own_from < range.start {
            parts.push(Part {
                range: *own_from..range.start,
                painter: Painter::Own,
            });
        }
        *own_from = range.end;
        parts.push(Part { range, painter });
    };
    for gap in gaps {
        let whole = ctx.shaped_form(&source[gap.cluster.clone()]);
        if gap.emoji {
            if let Some(face) = ctx.fonts.resolve_color_cluster(&whole) {
                cut(&mut own_from, gap.cluster.clone(), Painter::Face(face));
                continue;
            }
            /* The shell may have a colour face (issue #861). */
            if ctx.name_missing {
                note_emoji(&whole);
            }
            let parts = emoji_parts(ctx.fonts, &source[gap.cluster.clone()]);
            if !parts.is_empty() {
                for (range, face) in parts {
                    let at = gap.cluster.start;
                    cut(
                        &mut own_from,
                        at + range.start..at + range.end,
                        Painter::Face(face),
                    );
                }
                continue;
            }
            if gap.drawn_end == gap.cluster.end {
                continue;
            }
        }
        let face = ctx.resolve(own, &whole);
        if ctx.name_missing && !gap.emoji && face.is_none_or(|f| ctx.stands_in(&f)) {
            /* The shell may have a text face for what is missing (issue
            #763); until then this one shows it. */
            note_text(&whole, |c| own.covers(c));
        }
        if let Some(face) = face {
            cut(&mut own_from, gap.cluster.clone(), Painter::Face(face));
            continue;
        }
        if gap.drawn_end > gap.cluster.start {
            cut(
                &mut own_from,
                gap.drawn_end..gap.cluster.end,
                Painter::StandIn,
            );
            continue;
        }
        /* No face has all of it: the first that has the base, if there is
        more to the cluster than that. */
        let mut visible = whole.char_indices().filter(|&(_, c)| needs_glyph(c));
        let base = match (visible.next(), visible.next()) {
            (Some((at, c)), Some(_)) => ctx.resolve(own, &whole[at..at + c.len_utf8()]),
            _ => None,
        };
        cut(
            &mut own_from,
            gap.cluster.clone(),
            base.map_or(Painter::StandIn, Painter::Face),
        );
    }
    if own_from < source.len() {
        parts.push(Part {
            range: own_from..source.len(),
            painter: Painter::Own,
        });
    }
    parts
}

/// The visible stand-in for a cluster no loaded face draws.
struct StandIn<'f> {
    resolved: Resolved<'f>,
    glyph: ShapedGlyph,
}

impl<'f> StandIn<'f> {
    /// From the text's own face when it has the glyph, else the first face
    /// of the stack's walk that does; `None` when none does.
    fn of(fonts: &'f FontStack, own: &Resolved<'f>, px_size: f32) -> Option<Self> {
        let resolved = if own.face.covers(UNKNOWN_SYMBOL) {
            *own
        } else {
            let (id, face) = fonts.resolve_covering(UNKNOWN_SYMBOL)?;
            Resolved {
                id,
                face,
                synthesis: Synthesis::default(),
                matched: own.matched,
                metrics_id: Some(own.metrics_id.unwrap_or(own.id)),
            }
        };
        let mut text = [0u8; 4];
        let shaped = shape_text(
            resolved.face,
            UNKNOWN_SYMBOL.encode_utf8(&mut text),
            ShapingDirection::Ltr,
            px_size,
        );
        let glyph = shaped.glyphs.into_iter().find(|g| g.glyph_id != 0)?;
        Some(Self { resolved, glyph })
    }

    fn glyph_at(&self, cluster: u32) -> ShapedGlyph {
        ShapedGlyph {
            cluster,
            ends_clean: false,
            begins_clean: false,
            ..self.glyph.clone()
        }
    }
}

#[cfg(test)]
#[path = "glyph_fallback_tests.rs"]
mod tests;
