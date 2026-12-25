//! Text shaping via `rustybuzz` (pure-Rust HarfBuzz subset).
//!
//! Takes a logical string + base direction + font, returns visually-ordered
//! glyphs with positions (advance / offset) in scaled pixels.

use crate::fonts::LoadedFont;
use crate::justify_kashida::ALAPH;
use crate::language::LanguageForms;
use crate::script::{has_script, same_script};
use rustybuzz::ttf_parser::{GlyphId, Tag};
use rustybuzz::{
    BufferClusterLevel, Direction, Face, Feature, GlyphInfo, GlyphPosition, Script, ShapePlan,
    UnicodeBuffer,
};
use std::ops::Range;
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShapingDirection {
    Ltr,
    Rtl,
}

#[derive(Debug, Clone)]
pub struct ShapedGlyph {
    pub glyph_id: u32,
    /// Byte offset into the original logical string the glyph maps to.
    pub cluster: u32,
    pub x_advance: f32,
    pub y_advance: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    /// Issue #1293 — the text in front of this glyph's cluster, shaped without
    /// what follows, looks as it does here. At the start of the buffer it is
    /// not in it: the caller knows.
    pub ends_clean: bool,
    /// And a text that begins with the cluster, whatever length of it, looks
    /// as it does here behind the other.
    pub begins_clean: bool,
}

impl ShapedGlyph {
    /// The text on one side of the glyph was shaped in sight of the other.
    pub fn no_clean_cut(&mut self) {
        (self.ends_clean, self.begins_clean) = (false, false);
    }
}

#[derive(Debug, Clone)]
pub struct ShapedRun {
    pub glyphs: Vec<ShapedGlyph>,
    pub direction: ShapingDirection,
    /// Sum of `x_advance` across all glyphs, in scaled pixels.
    pub total_advance: f32,
}

/// Issue #701 — what one shaping buffer knows about the text around it.
///
/// A line is shaped in pieces (a script change, a face or size change, an
/// inline object), and a piece shaped on its own takes the forms of a
/// word that ends at its edges: an Arabic letter beside the seam turns
/// isolated / final instead of joining its neighbour. The context
/// characters are not shaped — they only tell the shaper (HarfBuzz's
/// pre- / post-context: Arabic joining reads up to five of them, skipping
/// marks) which letters the buffer's first and last characters join.
#[derive(Debug, Clone, Copy, Default)]
pub struct ShapeContext<'a> {
    /// Text logically BEFORE the buffer (its last characters matter).
    pub pre: &'a str,
    /// Text logically AFTER the buffer (its first characters matter).
    pub post: &'a str,
    /// Keep every combining mark in a cluster of its own instead of
    /// merging it into its base's (HarfBuzz's monotone-CHARACTERS cluster
    /// level; the default is monotone graphemes). The glyphs and their
    /// positions are the same either way — only the cluster values
    /// differ — so a caller that must split a base from its mark (a mark
    /// painted in another colour) can tell the two glyphs apart.
    pub mark_clusters: bool,
    /// Issue #855 — byte ranges of the BUFFER whose letters stand apart
    /// (character spacing): no optional ligature (`liga`, `clig`) forms in
    /// them or across their edges, as CSS asks for `letter-spacing`. A
    /// required one (`rlig`: lam-alef) always forms.
    pub no_ligatures: &'a [Range<u32>],
    /// Issue #912 — byte ranges of the BUFFER whose pairs of letters are not
    /// kerned.
    pub no_kerning: &'a [Range<u32>],
    /// Issue #912 — features of the font a byte range of the BUFFER asks for,
    /// or asks to leave out.
    pub features: &'a [(Range<u32>, [u8; 4], bool)],
    /// Issue #1454 — whose letters the buffer is set in, where the face has
    /// forms for the language.
    pub language: Option<LanguageForms>,
}

/// The end of a range that holds every text and is not the open one.
const PAST_EVERY_TEXT: u32 = u32::MAX - 1;

/// What `context` switches off, or on, in a buffer of `len` bytes. The fields are set
/// by hand: rustybuzz 0.20's `Feature::new` stores the end of `a..b` as
/// `b - 1` and its shaper then asks `cluster < end`, so the last character
/// would keep its ligatures. A whole buffer is said with the open range, for
/// which the shaper leaves the lookups out.
///
/// Issue #1449 — but not for the kerning of a right-to-left one: rustybuzz
/// 0.20.1 turns such a buffer around to read a `kern` table and, with nothing
/// of it asked for, not back. Its glyphs would stand from left to right.
fn switched(context: &ShapeContext<'_>, len: u32, direction: ShapingDirection) -> Vec<Feature> {
    let set = |tag: &[u8; 4], r: &Range<u32>, whole: u32, on: bool| Feature {
        tag: Tag::from_bytes(tag),
        value: u32::from(on),
        start: r.start,
        end: if r.end < len { r.end } else { whole },
    };
    let ligatures = |r| [b"liga", b"clig"].map(|tag| set(tag, r, u32::MAX, false));
    let joined = context.no_ligatures.iter().flat_map(ligatures);
    let to = match direction {
        ShapingDirection::Ltr => u32::MAX,
        ShapingDirection::Rtl => PAST_EVERY_TEXT,
    };
    let kerned = context
        .no_kerning
        .iter()
        .map(|r| set(b"kern", r, to, false));
    let asked = context.features.iter();
    let asked = asked.map(|(r, tag, on)| set(tag, r, u32::MAX, *on));
    joined.chain(kerned).chain(asked).collect()
}

/// Issue #701 — `true` when `c` continues the grapheme cluster before it
/// (UAX #29 `Grapheme_Cluster_Break` Extend / SpacingMark / ZWJ / emoji
/// modifier: a combining mark, a joiner, a variation selector). A shaping
/// buffer at the default cluster level folds such a character into the
/// cluster of its base; a caller that needs it apart (a seam right before
/// it) asks for [`ShapeContext::mark_clusters`].
pub fn continues_cluster(c: char) -> bool {
    use icu_properties::CodePointMapData;
    use icu_properties::props::GraphemeClusterBreak as Gcb;
    matches!(
        CodePointMapData::<Gcb>::new().get(c),
        Gcb::Extend | Gcb::SpacingMark | Gcb::ZWJ | Gcb::EModifier
    )
}

/// Issue #1287 — what the shaper reads out of a face's tables before it looks
/// at a text (which lookups a script, a direction and a set of features ask
/// for), kept with the face. It costs more than shaping a word, and a text in
/// many looks is shaped letter by letter.
#[derive(Default)]
pub(crate) struct ShapePlans(Mutex<Vec<(PlanKey, Arc<ShapePlan>)>>);

type PlanKey = (Direction, Script, Option<LanguageForms>, Vec<Feature>);

/// How many plans a face keeps: two directions, a few scripts, pairs and
/// ligatures on or off.
const KEPT_PLANS: usize = 24;

impl ShapePlans {
    /// The plan `rustybuzz::shape` would make for `buffer`, whose script and
    /// direction are known, in a `language` the face has forms for.
    fn of(
        &self,
        face: &Face<'_>,
        buffer: &UnicodeBuffer,
        language: Option<LanguageForms>,
        features: &[Feature],
    ) -> Arc<ShapePlan> {
        let (direction, script) = (buffer.direction(), buffer.script());
        let make = || {
            let script = (script != rustybuzz::script::UNKNOWN).then_some(script);
            #[cfg(test)]
            PLANS_MADE.set(PLANS_MADE.get() + 1);
            let told = language.and_then(LanguageForms::language);
            let plan = ShapePlan::new(face, direction, script, told.as_ref(), features);
            Arc::new(plan)
        };
        /* A plan for a part of one buffer serves no other text. */
        if features
            .iter()
            .any(|f| f.start != 0 || f.end < PAST_EVERY_TEXT)
        {
            return make();
        }
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let same =
            |(d, s, l, f): &PlanKey| (*d, *s, *l) == (direction, script, language) && f == features;
        if let Some((_, plan)) = kept.iter().find(|(key, _)| same(key)) {
            return Arc::clone(plan);
        }
        let plan = make();
        if kept.len() == KEPT_PLANS {
            kept.remove(0);
        }
        let key = (direction, script, language, features.to_vec());
        kept.push((key, Arc::clone(&plan)));
        plan
    }
}

#[cfg(test)]
thread_local! {
    /// How many plans were made: what shaping costs beside the glyphs.
    static PLANS_MADE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Shape `text` with `font` for the given base direction at the given pixel size.
///
/// Returns glyphs in **visual order** (left-to-right on screen for both LTR and RTL),
/// so a caller can pen them left-to-right with positive advances.
pub fn shape_text(
    font: &LoadedFont,
    text: &str,
    direction: ShapingDirection,
    px_size: f32,
) -> ShapedRun {
    shape_text_in_context(font, text, direction, px_size, ShapeContext::default())
}

/// [`shape_text`] with the text around the buffer as context (issue #701,
/// see [`ShapeContext`]). An empty context is exactly [`shape_text`].
pub fn shape_text_in_context(
    font: &LoadedFont,
    text: &str,
    direction: ShapingDirection,
    px_size: f32,
    context: ShapeContext<'_>,
) -> ShapedRun {
    let face = font.face_rustybuzz();

    let mut buffer = UnicodeBuffer::new();
    buffer.push_str(text);
    /* After the text: appending characters clears the post-context. */
    if !context.pre.is_empty() {
        buffer.set_pre_context(context.pre);
    }
    if !context.post.is_empty() {
        buffer.set_post_context(context.post);
    }
    if context.mark_clusters {
        buffer.set_cluster_level(BufferClusterLevel::MonotoneCharacters);
    }
    buffer.set_direction(match direction {
        ShapingDirection::Ltr => Direction::LeftToRight,
        ShapingDirection::Rtl => Direction::RightToLeft,
    });
    /* The script is that of the first letter. */
    buffer.guess_segment_properties();
    let features = switched(&context, text.len() as u32, direction);
    let language = font.with_forms(context.language);
    let plan = font.shape_plans().of(face, &buffer, language, &features);
    let glyph_buf = rustybuzz::shape_with_plan(face, &plan, buffer);
    let infos = glyph_buf.glyph_infos();
    let positions = glyph_buf.glyph_positions();

    let upem = face.units_per_em() as f32;
    let scale = px_size / upem;

    /* Issue #1293 — HarfBuzz marks where the two sides of a cut would look
    different, for sides set by the rules of one script: that of the first
    letter. A full stop without a letter is another glyph in Amiri. */
    let first = text.char_indices().find(|&(_, c)| has_script(c));
    let ends = |at: usize| at == 0 || first.is_none_or(|(letter, _)| letter < at);
    let begins = |at: usize| {
        let here = text[at..].chars().next().filter(|&c| c != ALAPH);
        at == 0 || first.is_none_or(|(_, script)| here.is_some_and(|c| same_script(c, script)))
    };

    let mut glyphs = Vec::with_capacity(infos.len());
    let mut total = 0.0_f32;
    for (i, (info, pos)) in infos.iter().zip(positions.iter()).enumerate() {
        let (at, clean) = (info.cluster as usize, !info.unsafe_to_break());
        let moved = match direction {
            ShapingDirection::Ltr => 0,
            ShapingDirection::Rtl => sign_moves_by(face, text, infos, positions, i),
        };
        let g = ShapedGlyph {
            glyph_id: info.glyph_id,
            cluster: info.cluster,
            x_advance: pos.x_advance as f32 * scale,
            y_advance: pos.y_advance as f32 * scale,
            x_offset: (pos.x_offset + moved) as f32 * scale,
            y_offset: pos.y_offset as f32 * scale,
            ends_clean: clean && ends(at),
            begins_clean: clean && begins(at),
        };
        total += g.x_advance;
        glyphs.push(g);
    }

    ShapedRun {
        glyphs,
        direction,
        total_advance: total,
    }
}

/// Issue #1497 — how far the glyph `i` of a text read from the right has to move,
/// in units of the face, when it is the first of a pair of signs.
///
/// The first of a pair stands on the right there. A pair that is kerned for text
/// read from the left narrows the advance of its first glyph alone (Cairo: `".`),
/// and that lets the glyph run into the letter in front of it instead of bringing
/// the second one nearer. It moves by as much as it was narrowed. A font made for
/// this direction moves its glyphs itself, and an old `kern` table gives each of
/// the two its half.
fn sign_moves_by(
    face: &Face<'_>,
    text: &str,
    infos: &[GlyphInfo],
    positions: &[GlyphPosition],
    i: usize,
) -> i32 {
    let (info, pos) = (&infos[i], &positions[i]);
    let sign = |c: char| !c.is_alphanumeric() && !c.is_whitespace() && !continues_cluster(c);
    let first = text[info.cluster as usize..].chars().next();
    if pos.x_offset != 0 || pos.x_advance == 0 || !first.is_some_and(sign) {
        return 0;
    }
    let own = face.glyph_hor_advance(GlyphId(info.glyph_id as u16));
    let by = own.map_or(0, |own| pos.x_advance - i32::from(own));
    let halved = |right: &GlyphPosition| (right.x_offset - by).abs() <= 1;
    match positions.get(i + 1).is_some_and(halved) {
        true => 0,
        false => by,
    }
}

#[cfg(test)]
#[path = "clean_cut_tests.rs"]
mod clean_cut_tests;

#[cfg(test)]
#[path = "shape_plan_tests.rs"]
mod shape_plan_tests;

#[cfg(test)]
#[path = "sign_row_tests.rs"]
mod sign_row_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn amiri() -> LoadedFont {
        LoadedFont::parse(
            "amiri".into(),
            include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec(),
        )
        .expect("font")
    }

    fn ids(run: &ShapedRun) -> Vec<u32> {
        run.glyphs.iter().map(|g| g.glyph_id).collect()
    }

    /// Issue #701 — the teh of `كتاب` shaped alone with its neighbours as
    /// context takes its MEDIAL form (the form a zero-width joiner on each
    /// side forces), not the isolated form it takes with no context. Only
    /// the joining forms come from the context: a face's contextual
    /// alternates (`calt`) still see the buffer alone, which is why the
    /// layout shapes a stretch that shares face and size as ONE buffer.
    #[test]
    fn context_gives_a_piece_its_joined_form() {
        let font = amiri();
        /* The forms a zero-width joiner forces; character clusters keep
        the joiners out of the teh's cluster. */
        let forced = |text: &str| {
            shape_text_in_context(
                &font,
                text,
                ShapingDirection::Rtl,
                24.0,
                ShapeContext {
                    mark_clusters: true,
                    ..ShapeContext::default()
                },
            )
        };
        let teh_in = |run: &ShapedRun, at: u32| -> u32 {
            run.glyphs
                .iter()
                .find(|g| g.cluster == at)
                .expect("teh glyph")
                .glyph_id
        };
        let medial = teh_in(&forced("\u{200D}ت\u{200D}"), 3);
        let alone = shape_text(&font, "ت", ShapingDirection::Rtl, 24.0);
        assert_ne!(ids(&alone), vec![medial], "isolated teh is not medial");
        let ctx = ShapeContext {
            pre: "ك",
            post: "اب",
            ..ShapeContext::default()
        };
        let joined = shape_text_in_context(&font, "ت", ShapingDirection::Rtl, 24.0, ctx);
        /* The context is never shaped: one glyph, the medial teh. */
        assert_eq!(ids(&joined), vec![medial]);
        /* Only the characters next to the buffer count: a space ends
        the word, so a teh after one is initial, not medial. */
        let initial = teh_in(&forced("ت\u{200D}"), 0);
        let after_space = shape_text_in_context(
            &font,
            "ت",
            ShapingDirection::Rtl,
            24.0,
            ShapeContext {
                pre: "ك ",
                post: "اب",
                ..ShapeContext::default()
            },
        );
        assert_eq!(ids(&after_space), vec![initial]);
    }

    /// Issue #701 — `mark_clusters` keeps a haraka in a cluster of its own
    /// and changes nothing else: same glyphs, same positions.
    #[test]
    fn marks_and_joiners_continue_a_cluster() {
        for c in ['\u{064E}', '\u{0651}', '\u{0301}', '\u{200D}', '\u{FE0F}'] {
            assert!(continues_cluster(c), "U+{:04X}", c as u32);
        }
        for c in ['\u{0628}', 'a', ' ', '\u{0640}'] {
            assert!(!continues_cluster(c), "U+{:04X}", c as u32);
        }
    }

    #[test]
    fn mark_clusters_split_a_base_from_its_mark_and_nothing_else() {
        let font = amiri();
        let text = "كَتَبَ";
        let plain = shape_text(&font, text, ShapingDirection::Rtl, 24.0);
        let split = shape_text_in_context(
            &font,
            text,
            ShapingDirection::Rtl,
            24.0,
            ShapeContext {
                mark_clusters: true,
                ..ShapeContext::default()
            },
        );
        let geom = |r: &ShapedRun| -> Vec<(u32, i32, i32, i32)> {
            r.glyphs
                .iter()
                .map(|g| {
                    let q = |v: f32| (v * 64.0).round() as i32;
                    (g.glyph_id, q(g.x_advance), q(g.x_offset), q(g.y_offset))
                })
                .collect()
        };
        assert_eq!(geom(&split), geom(&plain));
        let clusters = |r: &ShapedRun| -> Vec<u32> { r.glyphs.iter().map(|g| g.cluster).collect() };
        /* Graphemes: base + fatha share a cluster; characters: they don't. */
        assert_eq!(clusters(&plain), vec![8, 8, 4, 4, 0, 0]);
        assert_eq!(clusters(&split), vec![10, 8, 6, 4, 2, 0]);
    }
}
