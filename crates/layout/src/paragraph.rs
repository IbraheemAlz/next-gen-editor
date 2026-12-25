//! Paragraph layout: greedy logical-order line break, paragraph-level BiDi
//! levels reordered per line (issue #706), per-line shaping, optional
//! justify. Produces a [`ParagraphBox`] — the
//! hierarchical box tree of PHASE_3_RENDER_RTL.md §5.
//!
//! `layout_paragraph` owns all geometry: it positions every line within the
//! paragraph (`origin.y` stacks top-down, `origin.x` carries the alignment
//! offset) so the renderer only has to accumulate parent origins.
//!
//! Cost: O(N) calls to `shape_text` where N = number of line-break
//! opportunities. Acceptable for the PoC; Phase 3 will cache widths.

use crate::boxes::{
    LineBox, LineSegment, ParagraphBox, Point, PositionedGlyph, ReadsAs, Size, SpanFace, StyleSpan,
    TextAttrs, VisualRun,
};
use crate::break_rules::{BreakRules, SpaceShares, is_justify_space};
use crate::char_fx::script_shift;
use crate::check_box;
use crate::clear_break::Cleared;
use crate::format_marks::ParagraphSource;
use crate::glyph_fallback::{GapContext, ShapedText, fill_gaps, needs_filling};
use crate::line_fill::{ComposedLine, LineFiller, LineFit, blank_lead};
use crate::line_pitch::LineRoom;
use crate::marker::{ListMarker, MarkerLead, ShapedMarker, is_ticked};
use crate::missing_text::text_face;
use crate::probe::Probe;
use crate::tabs::{LineFrame, PlacedTab, TabRules};
use crate::watchdog::DegradeReason;
use std::borrow::Cow;
use std::mem::take;
use text_pipeline::{
    Alignment, FontStack, JustifyMode, ParagraphBidi, RunOrder, Script, ShapingDirection,
    SymbolFont, grapheme_boundaries,
    justify::is_arabic_codepoint,
    justify_kashida::{JoinRole, KashidaPriority, join_role, kashida_point},
    segment_by_script_class_in, shape_text,
};

/// Phase 7 — per-paragraph inline object metadata (image dimensions). The
/// engine populates this from `engine::Paragraph::inline_objects`; layout
/// looks the relevant entry up by `at == cluster` when shaping yields a
/// glyph for the U+FFFC OBJECT REPLACEMENT CHARACTER sentinel.
#[derive(Debug, Clone)]
pub struct InlineObjectInfo {
    /// `at` field of the paragraph's `engine::InlineObject`, in
    /// paragraph-byte coords.
    pub at: u32,
    /// Width / height in layout pixels (already scaled).
    pub width_px: f32,
    pub height_px: f32,
    /// What sits at this anchor.
    pub kind: InlineObjectInfoKind,
}

/// Phase 8a / issue #80 — discriminator for `InlineObjectInfo`. Image
/// anchors carry a rel id; note markers carry the displayed number
/// (`"1"`, `"iv"`, …, empty for an author-supplied custom mark) plus —
/// for a body-side REFERENCE — the anchor the paginator reserves band
/// space for. The self-mark heading a note body has no anchor.
#[derive(Debug, Clone)]
pub enum InlineObjectInfoKind {
    /// An in-line picture or (issue #856) drawing. Issues #945 / #1276 — the
    /// owning `width_px` / `height_px` are the room the line keeps for it:
    /// its box (that of an object on its side lies on its side too) and what
    /// its file says it takes past that.
    Image {
        picture: crate::InlinePicture,
        /// Where it stands in that room: the lower left corner of its
        /// unturned frame, from the pen to the right and from the baseline up.
        foot: crate::boxes::Point,
    },
    NoteMarker {
        text: String,
        anchor: Option<engine::NoteAnchor>,
    },
    /// Issue #275 — a legacy form field's check box, drawn at the pen
    /// (`crate::check_box`). `size_px`: a size of its own (`<w:size>`), else
    /// the run's.
    FormBox { checked: bool, size_px: Option<f32> },
    /// Issue #275 — a legacy drop-down list: the text of its chosen entry,
    /// one object for the caret.
    FormText { text: String },
    /// Issue #69 — a FLOATING image or drawing (`<wp:anchor>`). The sentinel glyph
    /// reserves no width; `width_px` / `height_px` on the owning
    /// [`InlineObjectInfo`] are the object's own extent, carried to the
    /// paginator through [`crate::boxes::FloatGlyph`] together with the
    /// frame-relative positioning `spec`.
    FloatingImage {
        /// Issue #191 — of a turned picture too, the owning `width_px` /
        /// `height_px` are the UNROTATED frame.
        picture: crate::InlinePicture,
        spec: crate::boxes::FloatSpec,
        /// Issue #82 — the object's wrap contract (kind, side, distances,
        /// polygon) in layout px, carried to the paginator on the
        /// [`crate::boxes::FloatGlyph`] so the wrap plan can cut text.
        wrap: crate::boxes::FloatWrap,
    },
    /// Issue #83 — a text box. Floating (`text_box.inline == false`) it
    /// behaves exactly like [`Self::FloatingImage`]; in-line it reserves
    /// its extent in the line like an inline image AND rides a
    /// [`crate::boxes::FloatGlyph`] (character / line frame) so the
    /// paginator positions the box at the glyph.
    TextBox {
        spec: crate::boxes::FloatSpec,
        wrap: crate::boxes::FloatWrap,
        text_box: Box<crate::boxes::TextBoxGlyph>,
        /// Issue #856 — the shape's own geometry when it is no plain
        /// rectangle (an ellipse, a rounded rectangle, a turned box).
        drawing: Option<std::sync::Arc<crate::DrawingBox>>,
        /// Its own size, and of one in line with the text where it stands in
        /// the room the line keeps, as in [`Self::Image`].
        size: crate::boxes::Size,
        foot: crate::boxes::Point,
    },
    /// Issue #357 — a `<w:sym>`: the sentinel shapes as `text` (the
    /// symbol's Unicode equivalent, `engine::run_content::symbol_char`)
    /// at the run's size, in the font it names ([`symbol_font`]) when that
    /// has the character, else in the first loaded face that does. One caret
    /// stop.
    Symbol { text: String, font: String },
    /// Issue #357 — a `<w:ptab>`: the sentinel is a tab whose stop is
    /// fixed by the margins / indents (`crate::tabs` resolves it), never
    /// by the paragraph's tab stops.
    PositionalTab {
        alignment: engine::run_content::PTabAlignment,
        relative_to: engine::run_content::PTabRelativeTo,
        leader: engine::run_content::PTabLeader,
    },
    /// Issue #858 — a formula, already set ([`crate::math::layout_formula`]).
    Math(std::sync::Arc<crate::math::MathBox>),
}

/// UTF-8 length of the U+FFFC anchor sentinel.
pub(crate) const SENTINEL_LEN: u32 = 3;

/// `true` for the objects whose sentinel shapes as a piece of its own:
/// note markers (issue #80), symbols and positional tabs (issue #357),
/// formulas (issue #858).
fn is_own_piece(kind: &InlineObjectInfoKind) -> bool {
    matches!(
        kind,
        InlineObjectInfoKind::NoteMarker { .. }
            | InlineObjectInfoKind::Symbol { .. }
            | InlineObjectInfoKind::FormBox { .. }
            | InlineObjectInfoKind::FormText { .. }
            | InlineObjectInfoKind::PositionalTab { .. }
            | InlineObjectInfoKind::Math(_)
    )
}

/// Issues #862 / #275 — the character of a box that is drawn, not shaped:
/// `ch` is a box character the face of its run does not have.
fn drawn_box(run_face: &text_pipeline::LoadedFont, ch: char) -> Option<char> {
    (check_box::is_drawn(ch) && !run_face.covers(ch)).then_some(ch)
}

/// A box CHARACTER as it is drawn: what it stands for, its size and advance,
/// and the square's offset (centred in the advance).
fn character_box(ch: char, px: f32) -> (char, (f32, f32), f32) {
    let advance = check_box::BOX_ADVANCE_EM * px;
    let offset = (check_box::BOX_ADVANCE_EM - check_box::BOX_SIDE_EM) / 2.0 * px;
    (ch, (px, advance), offset)
}

/// The size and advance of a legacy form field's box in a run of `px`: Word
/// starts the text behind it about 0.2 pt (a fortieth of a 10 pt em) further.
fn form_box_measure(size_px: Option<f32>, px: f32) -> (f32, f32) {
    let px = size_px.unwrap_or(px);
    (px, (check_box::BOX_SIDE_EM + 0.02) * px)
}

/// The note marker / symbol anchored exactly at paragraph byte `at`.
fn note_marker_at(objects: &[InlineObjectInfo], at: u32) -> Option<&InlineObjectInfo> {
    objects_at(objects, at).find(|o| is_own_piece(&o.kind))
}

/// The objects from byte `at` on: a paragraph's stand in the order of its text.
fn objects_from(objects: &[InlineObjectInfo], at: u32) -> &[InlineObjectInfo] {
    &objects[objects.partition_point(|o| o.at < at)..]
}

fn objects_at(objects: &[InlineObjectInfo], at: u32) -> impl Iterator<Item = &InlineObjectInfo> {
    let from = objects_from(objects, at);
    from.iter().take_while(move |o| o.at == at)
}

/// Byte offset of the first note-marker / symbol anchor strictly inside
/// `(from, before)`, so a text piece can be cut in front of it.
fn next_note_marker_start(objects: &[InlineObjectInfo], from: u32, before: u32) -> Option<u32> {
    objects_from(objects, from + 1)
        .iter()
        .take_while(|o| o.at < before)
        .find(|o| is_own_piece(&o.kind))
        .map(|o| o.at)
}

/// Issue #767 — the picture / text box whose U+FFFC sentinel a TEXT glyph
/// at paragraph byte `at` stands for. Note markers, symbols and positional
/// tabs are pieces of their own ([`is_own_piece`]) and never reach a text
/// glyph.
fn sentinel_object(objects: &[InlineObjectInfo], at: u32) -> Option<&InlineObjectInfo> {
    objects_at(objects, at).find(|info| {
        matches!(
            info.kind,
            InlineObjectInfoKind::Image { .. }
                | InlineObjectInfoKind::FloatingImage { .. }
                | InlineObjectInfoKind::TextBox { .. }
        )
    })
}

/// Issue #69 / #83 — a FLOATING object (a `<wp:anchor>` picture, a text
/// box that is not in line): its sentinel reserves no width and grows no
/// line; the paginator positions the object against its frame.
fn is_floating(kind: &InlineObjectInfoKind) -> bool {
    match kind {
        InlineObjectInfoKind::FloatingImage { .. } => true,
        InlineObjectInfoKind::TextBox { text_box, .. } => !text_box.inline,
        _ => false,
    }
}

/// Issue #767 — the advance a text glyph takes on a line: ONE rule for the
/// line builder ([`build_line`]) and the composer's width probe
/// ([`measure_text`]), so the breaker measures exactly what is painted. A
/// sentinel of an in-line picture / text box takes the object's reserved
/// width, a floating object's nothing, every other glyph its shaped
/// advance. (The probe used to sum the sentinel glyph's own advance — a few
/// px — so a line holding a picture overflowed the column.)
fn text_glyph_advance(object: Option<&InlineObjectInfo>, shaped: f32) -> f32 {
    match object {
        None => shaped,
        Some(info) if is_floating(&info.kind) => 0.0,
        Some(info) => info.width_px,
    }
}

/// Issues #357 / #790 — the face a short piece that stands for an object (a
/// symbol, a note mark) draws in: the span's own face when it maps all of
/// `text`, else the first loaded face that does
/// ([`FontStack::resolve_cluster`]), with the text it draws. Text no loaded
/// face has draws [`engine::run_content::UNKNOWN_SYMBOL`] instead (a visible
/// stand-in, never an invisible missing glyph).
fn symbol_face<'f>(
    fonts: &'f FontStack,
    text: &str,
    run_face: (&'f text_pipeline::FontId, &'f text_pipeline::LoadedFont),
) -> (
    &'f text_pipeline::FontId,
    &'f text_pipeline::LoadedFont,
    Cow<'static, str>,
) {
    let covering = |text: &str| {
        let own = text
            .chars()
            .all(|c| !text_pipeline::needs_glyph(c) || run_face.1.covers(c));
        if own {
            Some(run_face)
        } else {
            fonts
                .resolve_cluster(text, false, false)
                .map(|r| (r.id, r.face))
        }
    };
    if let Some((id, face)) = covering(text) {
        crate::missing_text::note_undrawn(text, face);
        return (id, face, Cow::Owned(text.to_string()));
    }
    crate::missing_text::note_text(text, |c| run_face.1.covers(c));
    let stand_in = engine::run_content::UNKNOWN_SYMBOL.to_string();
    let (id, face) = covering(&stand_in).unwrap_or(run_face);
    (id, face, Cow::Owned(stand_in))
}

/// Issue #1288 — what a `<w:sym>` of `font` is set in, in a run set in `run`:
/// in that font, where it is loaded or another stands in for it. Of a font
/// whose measures are all there is (Symbol, Wingdings) it has the line, and
/// stays in the run's face.
fn symbol_font<'f>(
    fonts: &'f FontStack,
    font: &str,
    sf: SpanFace<'_>,
    run: text_pipeline::Resolved<'f>,
) -> text_pipeline::Resolved<'f> {
    let named = Some(font).filter(|f| !f.trim().is_empty());
    let own = named.and_then(|f| text_face(fonts, Script::Common, Some(f), sf.bold, sf.italic));
    match own {
        Some(own) if own.matched.is_some() => own,
        Some(own) if own.metrics_id.is_some() => text_pipeline::Resolved {
            metrics_id: own.metrics_id,
            ..run
        },
        _ => run,
    }
}

/// Issues #763 / #790 — the face whose metrics a symbol or note mark drawn
/// in `drawn` takes (`VisualRun::metrics_font`): the run's own, so a glyph
/// borrowed from another face never moves a line. `None` when it draws in
/// the run's own face and the document names no other.
fn borrowed_metrics(
    own: &text_pipeline::Resolved<'_>,
    drawn: &text_pipeline::FontId,
) -> Option<text_pipeline::FontId> {
    let named = own.metrics_id.or((own.id != drawn).then_some(own.id));
    named.map(str::to_string)
}

/// Issue #730 — the symbol font (Symbol, Wingdings, Wingdings 2 / 3) a
/// piece is set in when the document names it and the stack holds no face
/// for that family. Such a run's codes mean nothing to the fallback face
/// that would shape them (a Word bullet is U+F0B7 in Symbol), so they are
/// read through the symbol-font table instead ([`symbol_piece`]); a stack
/// that DOES hold a face named like the family shapes the text as stored.
fn unloaded_symbol_font(fonts: &FontStack, script: Script, sf: SpanFace<'_>) -> Option<SymbolFont> {
    let family = sf.font_family?;
    let font = SymbolFont::of_family(family)?;
    fonts
        .resolve_detailed(script, Some(family), sf.bold, sf.italic)
        .is_some_and(|r| r.matched.is_none())
        .then_some(font)
}

/// Issue #730 — cut `slice` (a piece set in `font`) at the next symbol
/// code: `(byte length of the piece, Some(mapped))` when the piece IS one
/// symbol character (its Unicode equivalent), else `(length up to the next
/// symbol code or the whole slice, None)` — text that needs no mapping
/// keeps shaping as one piece. The text itself is never rewritten: a symbol
/// piece is shaped on its own ([`shape_symbol`]) from the mapped character
/// and keeps its source bytes as its range, so carets and hit tests still
/// address the stored text.
fn symbol_piece(slice: &str, font: SymbolFont) -> (usize, Option<char>) {
    for (i, ch) in slice.char_indices() {
        if let Some(mapped) = font.map_char(ch) {
            return if i == 0 {
                (ch.len_utf8(), Some(mapped))
            } else {
                (i, None)
            };
        }
    }
    (slice.len(), None)
}

pub struct ParagraphConfig<'a> {
    pub text: &'a str,
    /// Per-script font resolver — Latin and Arabic runs each shape against a
    /// covering face (PHASE_3_RENDER_RTL.md §13.A).
    pub fonts: &'a FontStack,
    /// Phase 7 — inline-object table. Indexed by sentinel byte (`at`).
    pub inline_objects: &'a [InlineObjectInfo],
    /// Resolved style spans covering `[0, text.len())` with no gaps. Runs split
    /// at span boundaries and shape at the span's `px_size` (rich text).
    pub spans: &'a [StyleSpan],
    pub base_direction: ShapingDirection,
    pub max_width: f32,
    pub line_height: f32,
    /// Issue #25 — `true` for `<w:spacing w:lineRule="exact">`: the line
    /// box is exactly `line_height` tall and tall glyphs clip instead of
    /// growing the envelope (Word "Exactly" spacing).
    pub line_height_exact: bool,
    pub alignment: Alignment,
    /// `<w:ind w:start>` — distance every line is offset from the leading
    /// margin. In layout px (already DPR-scaled).
    pub indent_start_px: f32,
    /// `<w:ind w:end>` — distance every line is offset from the trailing
    /// margin (shrinks the available content width).
    pub indent_end_px: f32,
    /// `<w:ind w:firstLine>` — extra leading-edge offset on the first line
    /// only. Mutually exclusive with `hanging_indent_px` (one is 0).
    pub first_line_indent_px: f32,
    /// `<w:ind w:hanging>` — distance the first line shifts back from
    /// `indent_start_px` (so subsequent lines hang in).
    pub hanging_indent_px: f32,
    /// The number (or bullet) of a list item, which stands on the first line
    /// in front of its text ([`crate::marker`]). `None` for every other
    /// paragraph.
    pub marker_text: Option<ListMarker>,
    /// The size of a [`Self::marker_text`] that says nothing about its look.
    pub px_size_for_marker: f32,
    /// Audit gap A.M3 — `<w:pPr><w:tabs>` custom stops, layout px from the
    /// leading MARGIN (before any indent, Word's ruler), paired with the
    /// stop's geometric kind. `Clear` entries are filtered out by the
    /// engine-wasm adapter before reaching us. The rule that picks a tab's
    /// stop is [`crate::tabs`]'s.
    pub tab_stops_px: &'a [TabStopPx],
    /// Issue #639 — the distance between automatic tab stops, layout px: the
    /// document's `<w:defaultTabStop>`, scaled like every other measure. A
    /// distance that is no usable grid (zero, negative, not finite) reads as
    /// [`DEFAULT_TAB_GRID_PT`].
    pub default_tab_px: f32,
    /// Issue #329 — Word's font-derived line pitch. `Some` makes every
    /// line as tall as its runs' faces say (`text_pipeline::LineMetrics`,
    /// Word's rule) times [`FontLinePitch::multiple`] instead of
    /// [`Self::line_height`]; `line_height` then only feeds the heuristics
    /// that need a nominal line (float-cutout band minimums). Ignored when
    /// [`Self::line_height_exact`] is set. Issue #475 — engine-wasm passes
    /// `Some` for every document (one model); `None` is the configured-
    /// pitch model, left for layout callers outside a document (unit
    /// fixtures, `format-pdf` tests, `tools/corpus-native`'s reduced
    /// layout).
    pub font_line: Option<FontLinePitch>,
    /// Issue #326 — automatic hyphenation for this paragraph (`None`: off —
    /// `<w:autoHyphenation/>` unset, `<w:suppressAutoHyphens/>`, or no text
    /// in a language with patterns). Off is byte-identical to the
    /// pre-#326 composer.
    pub hyphenation: Option<&'a crate::hyphen::AutoHyphenation<'a>>,
    /// Issue #603 — what the text's break characters do to the lines.
    pub breaks: BreakRules<'a>,
}

impl<'a> ParagraphConfig<'a> {
    /// The same text in other spans, without a number: to measure it.
    pub(crate) fn with_spans<'s>(&self, spans: &'s [StyleSpan]) -> ParagraphConfig<'s>
    where
        'a: 's,
    {
        ParagraphConfig {
            text: self.text,
            fonts: self.fonts,
            inline_objects: self.inline_objects,
            spans,
            base_direction: self.base_direction,
            max_width: self.max_width,
            line_height: self.line_height,
            line_height_exact: self.line_height_exact,
            alignment: self.alignment,
            indent_start_px: self.indent_start_px,
            indent_end_px: self.indent_end_px,
            first_line_indent_px: self.first_line_indent_px,
            hanging_indent_px: self.hanging_indent_px,
            marker_text: None,
            px_size_for_marker: self.px_size_for_marker,
            tab_stops_px: self.tab_stops_px,
            default_tab_px: self.default_tab_px,
            font_line: self.font_line,
            hyphenation: self.hyphenation,
            breaks: self.breaks,
        }
    }
}

/// Issue #329 — Word's line pitch for a paragraph of a `.docx` document
/// (`<w:spacing w:lineRule>` `auto` / `atLeast`; `exact` stays on the
/// configured pitch): a line's single height is the largest
/// `ascent + line gap` plus the largest `descent` among its runs' faces
/// (each run's [`VisualRun::metrics_font`], else its own face), at the
/// run's size. What a line makes of it is [`crate::line_pitch`]'s rule.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontLinePitch {
    /// `lineRule="auto"` multiple (`w:line / 240`); `1.0` is single.
    pub multiple: f32,
    /// `lineRule="atLeast"` floor in layout px; `0.0` for `auto`.
    pub at_least: f32,
    /// `(ascent + line gap, descent)` in layout px of one line in the
    /// paragraph MARK's face at its size: what sizes a line with no text
    /// run: an empty paragraph, a doubled soft break. A line with text never
    /// follows the mark ([`crate::line_pitch`]).
    pub empty: (f32, f32),
}

pub use crate::tabs::{DEFAULT_TAB_GRID_PT, TabKind, TabStopPx};

/// Lay out `cfg.text` into a [`ParagraphBox`] with positioned lines.
///
/// The returned box has `origin == (0, 0)`; the page assembler sets the
/// paragraph's position when stacking it onto a `PageBox`.
pub fn layout_paragraph(cfg: ParagraphConfig<'_>) -> ParagraphBox {
    layout_paragraph_in(cfg, None).paragraph
}

/// Issue #460 — lay out only the FRAGMENT `range` of `cfg.text` (a
/// paragraph's lines that moved to a column of another width), exactly as
/// those bytes would sit inside the whole paragraph: a fragment that does
/// not start the paragraph has no first-line indent and no list marker; one
/// that does not end it justifies its last line like any line broken in
/// mid-paragraph. Runs keep their paragraph-absolute source ranges.
///
/// `range` is a run of whole lines of some earlier layout of the paragraph:
/// `range.start` is the first line's first byte and `range.end` the last
/// line's end. A soft-break line that holds nothing (two separators in a
/// row) belongs to the fragment when its byte lies in `start ..= end`.
pub fn layout_paragraph_fragment(
    cfg: ParagraphConfig<'_>,
    range: std::ops::Range<usize>,
) -> ParagraphBox {
    let end = range.end.min(cfg.text.len());
    let start = range.start.min(end);
    layout_paragraph_in(cfg, Some(start..end)).paragraph
}

fn layout_paragraph_in(
    cfg: ParagraphConfig<'_>,
    fragment: Option<std::ops::Range<usize>>,
) -> WrappedParagraph {
    /* Issue #857 — hidden text is not composed. */
    if let Some(shown) = crate::hidden::Shown::of(&cfg) {
        let fragment = fragment.map(|r| shown.range(r));
        return shown
            .compose(cfg, |cfg| layout_paragraph_in(cfg, fragment))
            .restored(&shown);
    }
    /* Issue #1189 — small text over words. */
    if let Some(guided) = crate::guide::Guided::of(&cfg) {
        return guided
            .compose(cfg, |cfg| layout_paragraph_in(cfg, fragment))
            .with_guides(&guided);
    }
    /* Whoever asks for the span or the object at a place looks it up. */
    debug_assert!(cfg.spans.windows(2).all(|w| w[0].end <= w[1].start));
    debug_assert!(cfg.inline_objects.is_sorted_by_key(|o| o.at));
    /* `<w:ind w:start|end>` shrinks the available content width. First-line
    indent is applied per-line below. The remaining alignment math operates
    in the shrunken content space — alignment_origin_x positions inside it
    — and the leading-edge shift drops onto the line origin. */
    let content_width = (cfg.max_width - cfg.indent_start_px - cfg.indent_end_px).max(0.0);
    /* Issue #460 — where the fragment sits in its paragraph (a whole
    paragraph is both). */
    let starts_paragraph = fragment.as_ref().is_none_or(|r| r.start == 0);
    let ends_paragraph = fragment.as_ref().is_none_or(|r| r.end >= cfg.text.len());
    let first_line_index = usize::from(!starts_paragraph);
    let fragment_start = fragment.as_ref().map_or(0, |r| r.start as u32);
    /* The number of a list item stands on the paragraph's first line. */
    let number = if starts_paragraph {
        ShapedMarker::of(&cfg)
    } else {
        None
    };
    let number_lead = number.as_ref().map(ShapedMarker::lead);
    /* Issue #760 — every line is broken, justified and aligned in ITS
    width: the first line's is narrowed (widened) by the first-line
    (hanging) indent. */
    let widths = LineWidths::of(&cfg, content_width);
    let mut composed = match &fragment {
        None => compose_lines(&cfg, widths, number_lead),
        Some(range) => compose_fragment(&cfg, widths, range.clone(), number_lead),
    };

    /* Justify every line except the last and any hard-broken (overflow)
    line — a soft break stretches its line too (issue #603). */
    let mut strokes_capped = false;
    if cfg.alignment == Alignment::Justify {
        let last = composed.len().saturating_sub(1);
        for (i, line) in composed.iter_mut().enumerate() {
            if line.squeezed {
                squeeze_line(&mut line.line, line.width - line.lead, &cfg, line.last_tab);
                continue;
            }
            /* Issue #460 — a fragment's last line is the paragraph's last
            only when the fragment ends the paragraph. */
            if i == last && ends_paragraph {
                continue;
            }
            strokes_capped |= justify_ended_line(
                &mut line.line,
                line.broke,
                line.width - line.lead,
                &cfg,
                line.last_tab,
            );
        }
    }

    /* Issue #1071 — in a cell of another width the same line stands
    elsewhere, unless something else measures from the edges too. */
    let bare = fragment.is_none()
        && number.is_none()
        && cfg.inline_objects.is_empty()
        && cfg.tab_stops_px.is_empty()
        && [cfg.indent_start_px, cfg.indent_end_px, widths.offset(0)] == [0.0; 3];
    let fits_from = match &composed[..] {
        [] => Some(0.0),
        [only] => only.needs.map(|needs| needs.max(only.line.width)),
        _ => None,
    }
    .filter(|_| bare);

    let rtl = matches!(cfg.base_direction, ShapingDirection::Rtl);
    /* Leading-edge offset: distance from the box's logical-left edge (in
    layout coords, `origin.x = 0`) to the line's leading content edge. For
    LTR that's `indent_start_px`; for RTL it's `indent_end_px` because
    "leading" is the right side. The trailing edge is mirrored. */
    let (leading_off, trailing_off) = if rtl {
        (cfg.indent_end_px, cfg.indent_start_px)
    } else {
        (cfg.indent_start_px, cfg.indent_end_px)
    };

    /* Position each line within the paragraph. `origin.y` stacks by the
    accumulated height of preceding lines; each line's height is its own max
    ascent + max descent over its runs (Backlog #5 — dynamic line height), so
    a line carrying a larger span grows to fit instead of clipping. `origin.x`
    carries the alignment offset + the leading-edge indent so the renderer
    stays a pure accumulator. */
    let mut lines: Vec<LineBox> = Vec::with_capacity(composed.len());
    let mut y = 0.0_f32;
    /* How far the first line's text stands behind the line's start. */
    let mut first_lead = 0.0_f32;
    for (i, composed) in composed.into_iter().enumerate() {
        let ComposedLine {
            mut line,
            broke,
            width: avail,
            to_margin,
            last_tab: _,
            squeezed: _,
            lead,
            needs: _,
        } = composed;
        if i == 0 {
            first_lead = lead;
        }
        let on_it = number.as_ref().filter(|_| i == 0).map(|n| &n.line);
        LineRoom::of(&cfg, &line, on_it).give(&mut line);
        /* First-line indent / hanging: hanging shifts the first line *back*
        toward the leading edge; firstLine shifts it *forward* into the body.
        Both already in layout px. Subsequent lines — soft-wrapped OR forced
        by a soft break (Shift+Enter) — hug `leading_off` (the Golden Rule;
        see `first_line_offset_px`). Issue #460 — a fragment that does not
        start the paragraph has no first line. Issue #760 — `avail` is the
        width the line was broken in. */
        let first_line_extra = widths.offset(i + first_line_index);
        /* Issue #702 — the white space a wrapped line ends with hangs past
        the trailing margin: only the ink is aligned. */
        let hang = hanging_advance(&line, cfg.text, broke, avail);
        let inner_origin = text_origin_x(&line, lead, hang, avail, cfg.base_direction);
        /* The first-line indent insets the LEADING edge. For LTR that edge is
        the physical LEFT, so the line origin shifts right by `first_line_extra`.
        For RTL the leading edge is the physical RIGHT: the shrunken width above
        + RTL right-alignment already pull that right edge inward, so adding
        `first_line_extra` to the (physical-left) origin as well DOUBLE-counts —
        and under Start alignment it cancels algebraically, zeroing the indent
        (the dead `▽` marker). RTL therefore contributes nothing to the origin
        here; the inset lives entirely in the reduced width. Hanging
        (`first_line_extra < 0`) rides the same path — it grows the width,
        pushing the first line's leading edge OUT past the body indent. */
        let first_line_origin_shift = if rtl { 0.0 } else { first_line_extra };
        /* Issue #808 — a line that a tab stop took past the trailing indent
        ends at the margin: for RTL the box's own left edge. */
        let left = if rtl && to_margin { 0.0 } else { leading_off };
        line.origin = Point {
            x: left + first_line_origin_shift + inner_origin,
            y,
        };
        y += line.height;
        lines.push(line);
        /* `trailing_off` participates only by shrinking `content_width`. */
        let _ = trailing_off;
    }

    /* An empty paragraph (no text → no lines) still occupies one
    line's worth of vertical space and carries one zero-width
    placeholder line so the hit-test geometry can locate it. Without
    the line the caret cannot find its host paragraph after pressing
    Enter — `caret_rect_geom` falls back to `geom.first()` and the
    caret visibly jumps to (0, 0). Without the height the cell
    containing the placeholder collapses to zero. Issue #370 — the line
    is the paragraph MARK's: sized from the zero-width mark span the
    caller passes (`crate::mark`), not from the document default. */
    if lines.is_empty() {
        /* Issue #760 — the placeholder is the paragraph's first line: it sits
        where typed text would start, at the first-line (hanging) indent,
        exactly like a text line (`first_line_origin_shift` above). */
        let first_line_origin_shift = if rtl {
            0.0
        } else {
            widths.offset(first_line_index)
        };
        let order = cfg.spans.first().and_then(|mark| mark.fx.order);
        let complex = order.map_or(rtl, |order| order != RunOrder::LeftToRight);
        let (baseline, height) = crate::mark::empty_line_extents(
            cfg.fonts,
            cfg.spans.first(),
            complex,
            cfg.line_height,
            cfg.line_height_exact,
        );
        let mut line = LineBox {
            origin: Point::default(),
            baseline,
            height,
            spare: 0.0,
            width: 0.0,
            runs: Default::default(),
            alignment: cfg.alignment,
            /* Empty paragraph → caret at offset 0 (issue #460: an empty
            fragment's caret sits at the fragment's start). */
            source_start: fragment_start,
            segments: Vec::new(),
            segment: 0,
            hyphen: crate::boxes::LineHyphen::None,
        };
        /* Issue #329 — under the font-derived pitch the empty line takes
        the paragraph mark's face (`FontLinePitch::empty`). */
        let number_line = number.as_ref().map(|n| &n.line);
        if cfg.font_line.is_some() || cfg.line_height_exact {
            LineRoom::of(&cfg, &line, number_line).give(&mut line);
        } else if let Some(number) = number_line {
            let room = LineRoom::of(&cfg, number, None);
            let descent = (line.height - line.baseline).max(room.descent);
            line.baseline = line.baseline.max(room.ascent);
            line.height = line.baseline + descent;
        }
        let frame = widths.frame(first_line_index);
        let lead = blank_lead(&TabRules::of(&cfg, number_lead), frame);
        first_lead = lead;
        line.origin.x = leading_off
            + first_line_origin_shift
            + text_origin_x(&line, lead, 0.0, frame.width, cfg.base_direction);
        y = line.height;
        lines.push(line);
    }
    let height = y;
    let marker = number
        .zip(lines.first())
        .and_then(|(n, first)| n.beside(first, first_lead, cfg.base_direction));
    let _ = trailing_off;
    let paragraph = ParagraphBox {
        origin: Point::default(),
        size: Size {
            width: cfg.max_width,
            height,
        },
        lines,
        direction: cfg.base_direction,
        marker,
        source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        bars: Vec::new(),
        keep_next: false,
        flow: crate::boxes::ParaFlow {
            fits_from,
            ticked: is_ticked(&cfg),
            ..Default::default()
        },
        review_mark: None,
        source: Some(ParagraphSource::of(&cfg)),
    };
    WrappedParagraph {
        paragraph,
        degraded: strokes_capped.then_some(DegradeReason::KashidaCapped),
    }
}

impl ParagraphBox {
    /// Issue #1071 — whether [`Self::move_to_width`] makes of it what laying
    /// it out in a column `width` wide does.
    pub fn stands_in(&self, width: f32) -> bool {
        self.flow.fits_from.is_some_and(|least| least <= width)
            && self.borders.is_none()
            && self.shading.is_none()
            && self.bars.is_empty()
    }

    /// Stand in a column `width` wide, which [`Self::stands_in`] says it can.
    pub fn move_to_width(&mut self, width: f32) {
        self.size.width = width;
        for line in &mut self.lines {
            line.origin.x = text_origin_x(line, 0.0, 0.0, width, self.direction);
        }
    }
}

/// Issue #82 — lay out a paragraph whose bands are cut by floating
/// objects. `cutouts` are horizontal exclusion intervals in
/// paragraph-box-relative px (x from the box's left edge, y from the top
/// of the whole paragraph — see `crate::wrap::WrapCutout`).
///
/// **Empty `cutouts` is exactly [`layout_paragraph`]** — the pre-#82
/// composer, byte-for-byte, so every document without a wrapping float
/// keeps its pinned geometry fingerprint by construction.
///
/// With cutouts the composer walks the paragraph band by band (one band
/// = one nominal line height at the running `y`):
///
/// * the content box (after indents; the first line's leading edge also
///   takes the first-line / hanging offset) minus every cutout touching
///   the band yields the band's [`LineSegment`]s — *a line is a set of
///   horizontal ranges*;
/// * segments narrower than [`crate::wrap::MIN_SEGMENT_LINE_HEIGHTS`]
///   nominal line heights are skipped (a sliver beside an image);
/// * the usable segments are filled in **reading order** (left → right
///   for an LTR paragraph, right → left for RTL), one greedy line each,
///   breaking only at UAX #14 opportunities — a word that fits nowhere in
///   a cut band moves on; only a full-width band force-breaks inside a
///   word, exactly like the unwrapped composer;
/// * the lines of one band share `origin.y`, `baseline` and `height`
///   (one band, one baseline); each is aligned inside its own segment;
/// * a band with no usable segment (top-and-bottom wrap, a one-sided
///   wrap rule, only slivers) or in which nothing fit jumps `y` to the
///   next cutout bottom edge.
/// * behind a "Text Wrapping" break (issue #1077) `y` goes below the objects
///   beside its line ([`crate::clear_break`]).
///
/// Termination by construction: every band either consumes text or
/// moves `y` strictly past the bottom of a cutout it intersected, and
/// there are finitely many cutouts. A defensive band cap backs that up —
/// past it the remainder is composed ignoring the cutouts (it paints,
/// nothing is dropped) and the outcome carries
/// [`DegradeReason::FloatWrapCapped`] (issue #347: an escape hatch is
/// never silent, `.claude/rules/render.md` "Layout self-defense").
pub fn layout_paragraph_wrapped(
    cfg: ParagraphConfig<'_>,
    cutouts: &[crate::wrap::WrapCutout],
) -> WrappedParagraph {
    let band_cap = wrap_band_cap(cfg.text.len(), cutouts.len());
    layout_paragraph_wrapped_with_cap(cfg, cutouts, band_cap)
}

/// Issue #347 — a wrapped paragraph and what its composer had to give up
/// to finish it.
#[derive(Debug, Clone)]
#[must_use = "a capped wrap must be reported (DegradeReason::FloatWrapCapped)"]
pub struct WrappedParagraph {
    /// The laid-out paragraph. Always complete: a capped composer paints
    /// the rest of the text, it never drops it.
    pub paragraph: ParagraphBox,
    /// `Some(FloatWrapCapped)` when the band cap was hit and the
    /// remainder of the paragraph was composed ignoring its cutouts;
    /// `Some(KashidaCapped)` when a line got white room for its strokes.
    pub degraded: Option<DegradeReason>,
}

impl WrappedParagraph {
    /// With the stored offsets of the text `shown` hides a part of.
    fn restored(self, shown: &crate::hidden::Shown<'_>) -> Self {
        Self {
            paragraph: shown.restore(self.paragraph),
            ..self
        }
    }

    /// With the small texts over its words (issue #1189).
    fn with_guides(self, guided: &crate::guide::Guided) -> Self {
        Self {
            paragraph: guided.over_words(self.paragraph),
            ..self
        }
    }
}

/// Issue #82 / #347 — the defensive cap on composed bands: generous,
/// since every byte could be its own line and every cutout could force
/// one skip per edge (so no finite plan reaches it — see
/// [`layout_paragraph_wrapped`]).
pub fn wrap_band_cap(text_len: usize, cutouts: usize) -> usize {
    text_len + 2 * cutouts + 16
}

/// [`layout_paragraph_wrapped`] with an explicit band cap. Production
/// passes [`wrap_band_cap`]; the seam exists because no finite plan can
/// reach the real cap, so the escape hatch has to be forced to be tested
/// (issue #347).
pub fn layout_paragraph_wrapped_with_cap(
    cfg: ParagraphConfig<'_>,
    cutouts: &[crate::wrap::WrapCutout],
    band_cap: usize,
) -> WrappedParagraph {
    layout_wrapped_in(cfg, cutouts, band_cap, None)
}

/// Issue #1360 — [`layout_paragraph_fragment`] around `cutouts`, which are in
/// the space of the fragment's own lines.
pub fn layout_fragment_wrapped(
    cfg: ParagraphConfig<'_>,
    cutouts: &[crate::wrap::WrapCutout],
    band_cap: usize,
    range: std::ops::Range<usize>,
) -> WrappedParagraph {
    let end = range.end.min(cfg.text.len());
    let start = range.start.min(end);
    layout_wrapped_in(cfg, cutouts, band_cap, Some(start..end))
}

fn layout_wrapped_in(
    cfg: ParagraphConfig<'_>,
    cutouts: &[crate::wrap::WrapCutout],
    band_cap: usize,
    fragment: Option<std::ops::Range<usize>>,
) -> WrappedParagraph {
    if cutouts.is_empty() {
        return layout_paragraph_in(cfg, fragment);
    }
    if cfg.text.is_empty() {
        let (content, rtl) = first_line_box(&cfg);
        let band_h = crate::wrap::nominal_band(cfg.line_height);
        let least = crate::wrap::MIN_SEGMENT_LINE_HEIGHTS * band_h;
        let mut whole = layout_paragraph_in(cfg, None);
        empty_line_beside(&mut whole.paragraph, cutouts, content, (rtl, least));
        return whole;
    }
    if let Some(shown) = crate::hidden::Shown::of(&cfg) {
        let fragment = fragment.map(|r| shown.range(r));
        return shown
            .compose(cfg, |cfg| {
                layout_wrapped_in(cfg, cutouts, band_cap, fragment)
            })
            .restored(&shown);
    }
    if let Some(guided) = crate::guide::Guided::of(&cfg) {
        return guided
            .compose(cfg, |cfg| {
                layout_paragraph_wrapped_with_cap(cfg, cutouts, band_cap)
            })
            .with_guides(&guided);
    }
    use crate::wrap::{MIN_SEGMENT_LINE_HEIGHTS, next_band_edge, segments_for_band};

    /* Only a fragment that starts the paragraph has its first line. */
    let starts_paragraph = fragment.as_ref().is_none_or(|r| r.start == 0);
    let number = starts_paragraph.then(|| ShapedMarker::of(&cfg)).flatten();
    let rtl = matches!(cfg.base_direction, ShapingDirection::Rtl);
    let content_width = (cfg.max_width - cfg.indent_start_px - cfg.indent_end_px).max(0.0);
    let leading_off = if rtl {
        cfg.indent_end_px
    } else {
        cfg.indent_start_px
    };
    /* Physical content box inside the paragraph box. `leading_off` is the
    LEFT inset for LTR; for RTL the left inset is the trailing (`start`)
    indent — i.e. `indent_end_px`, which is what `leading_off` holds. */
    let box_x0 = leading_off;
    let box_x1 = leading_off + content_width;
    let widths = LineWidths::of(&cfg, content_width);
    let band_h = crate::wrap::nominal_band(cfg.line_height);
    let min_seg = MIN_SEGMENT_LINE_HEIGHTS * band_h;
    let filler = LineFiller::new(&cfg, number.as_ref().map(ShapedMarker::lead));
    let mut soft = soft_break_segments(cfg.text);
    if let Some(range) = &fragment {
        soft.retain_mut(|(lo, hi)| {
            let empty = lo == hi;
            (*lo, *hi) = ((*lo).max(range.start), (*hi).min(range.end));
            *lo < *hi || (empty && lo == hi)
        });
        if soft.is_empty() {
            soft.push((range.start, range.end));
        }
    }

    let mut lines: Vec<LineBox> = Vec::new();
    /* How far the first line's text stands behind the line's start. */
    let mut first_lead = 0.0_f32;
    let mut y = 0.0_f32;
    let mut soft_idx = 0_usize;
    let mut start = soft[0].0;
    /* Defensive cap (see the doc comment): past it the cutouts are
    ignored and the outcome reports `FloatWrapCapped`. */
    let mut bands = 0_usize;
    let mut capped = false;
    let mut strokes_capped = false;
    while soft_idx < soft.len() {
        bands += 1;
        let ignore_cuts = bands > band_cap;
        capped |= ignore_cuts;
        let cuts: &[crate::wrap::WrapCutout] = if ignore_cuts { &[] } else { cutouts };
        /* The number stands on the first line the paragraph gets to fill. */
        let opens = lines.is_empty() && starts_paragraph;
        let on_band = number.as_ref().filter(|_| opens).map(|n| &n.line);
        /* Issue #760 — the same first-line offset the unwrapped composer
        breaks with (`LineWidths`). */
        let fl = widths.offset(lines.len() + usize::from(!starts_paragraph));
        let (cx0, cx1) = if rtl {
            (box_x0, (box_x1 - fl).max(box_x0))
        } else {
            ((box_x0 + fl).min(box_x1), box_x1)
        };
        /* Compose the band against the nominal height first. A band whose
        lines grow taller (a big run, an inline image) may reach a cutout
        the nominal band missed — re-compose once against the measured
        height, and keep the taller query if the segments changed. Two
        attempts at most: bounded by construction. */
        let mut query_h = band_h;
        let mut band = compose_band(
            &filler,
            &soft,
            soft_idx,
            start,
            opens,
            on_band,
            (cx0, cx1),
            cuts,
            y,
            query_h,
            min_seg,
        );
        if let Some(b) = &band
            && b.height > query_h + 0.01
        {
            let taller = segments_for_band(cx0, cx1, cuts, y, y + b.height);
            if taller != b.all {
                query_h = b.height;
                band = compose_band(
                    &filler,
                    &soft,
                    soft_idx,
                    start,
                    opens,
                    on_band,
                    (cx0, cx1),
                    cuts,
                    y,
                    query_h,
                    min_seg,
                );
            }
        }
        let Some(band) = band else {
            /* Nothing usable / nothing fit: skip to where the band next
            changes. `next_band_edge` is strictly below `y` whenever a
            cutout touches the band — and one must, or the band would be
            full-width and the force-break would have placed text. */
            y = next_band_edge(cuts, y, y + query_h)
                .filter(|&e| e > y)
                .unwrap_or(y + band_h);
            continue;
        };
        soft_idx = band.soft_idx;
        start = band.start;
        y += band.height;
        if let Some(cleared) = band.cleared {
            y = cleared.next_line(cuts, rtl, y, band_h);
        }
        if opens {
            first_lead = band.lead;
        }
        strokes_capped |= band.strokes_capped;
        lines.extend(band.lines);
    }

    let marker = number
        .zip(lines.first())
        .and_then(|(n, first)| n.beside(first, first_lead, cfg.base_direction));
    let paragraph = ParagraphBox {
        origin: Point::default(),
        size: Size {
            width: cfg.max_width,
            height: y,
        },
        lines,
        direction: cfg.base_direction,
        marker,
        source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
        fields: Vec::new(),
        page_break_after_line: Vec::new(),
        borders: None,
        shading: None,
        bars: Vec::new(),
        keep_next: false,
        flow: crate::boxes::ParaFlow {
            ticked: is_ticked(&cfg),
            ..Default::default()
        },
        review_mark: None,
        source: Some(ParagraphSource::of(&cfg)),
    };
    WrappedParagraph {
        paragraph,
        degraded: capped
            .then_some(DegradeReason::FloatWrapCapped)
            .or(strokes_capped.then_some(DegradeReason::KashidaCapped)),
    }
}

/// Where the first line of a paragraph stands in its box, from its left edge
/// to its right one, and whether it is read from the right.
fn first_line_box(cfg: &ParagraphConfig<'_>) -> ((f32, f32), bool) {
    let rtl = matches!(cfg.base_direction, ShapingDirection::Rtl);
    let width = (cfg.max_width - cfg.indent_start_px - cfg.indent_end_px).max(0.0);
    let off = LineWidths::of(cfg, width).offset(0);
    let left = match rtl {
        true => cfg.indent_end_px,
        false => cfg.indent_start_px,
    };
    let right = left + width;
    let line = match rtl {
        true => (left, (right - off).max(left)),
        false => ((left + off).min(right), right),
    };
    (line, rtl)
}

/// Issue #185 — a paragraph without text goes around what stands in its column
/// too: its line is where a letter typed into it would be. Each step goes past
/// the end of a cutout.
fn empty_line_beside(
    p: &mut ParagraphBox,
    cuts: &[crate::wrap::WrapCutout],
    (x0, x1): (f32, f32),
    (rtl, least): (bool, f32),
) {
    let Some(line) = p.lines.first_mut() else {
        return;
    };
    let (from, height) = (line.origin, line.height.max(1.0));
    let mut y = from.y;
    let part = loop {
        let all = crate::wrap::segments_for_band(x0, x1, cuts, y, y + height);
        if all.len() == 1 && all[0].x0 <= x0 && all[0].x1 >= x1 {
            break None;
        }
        let wide = |s: &LineSegment| s.width() >= least;
        let part = match rtl {
            true => all.iter().rposition(wide),
            false => all.iter().position(wide),
        };
        if let Some(part) = part {
            break Some((all, part));
        }
        let edge = crate::wrap::next_band_edge(cuts, y, y + height);
        match edge.filter(|&e| e > y) {
            Some(edge) => y = edge,
            None => break None,
        }
    };
    line.origin.y = y;
    if let Some((all, part)) = part {
        /* As far along its part as it was along the whole line: at its
        start, its middle or its end. */
        let along = ((from.x - x0) / (x1 - x0).max(1.0)).clamp(0.0, 1.0);
        line.origin.x = all[part].x0 + along * all[part].width();
        line.segments = all;
        line.segment = part;
    }
    let to = line.origin;
    p.size.height += to.y - from.y;
    if let Some(number) = &mut p.marker {
        number.line.origin.x += to.x - from.x;
        number.line.origin.y += to.y - from.y;
    }
}

/// Issue #82 — one composed band of [`layout_paragraph_wrapped`]: its
/// finished lines (geometry set), total height, and the composer cursor
/// after it.
struct Band {
    lines: Vec<LineBox>,
    /// How far the text of its first line stands behind that line's start.
    lead: f32,
    all: Vec<LineSegment>,
    height: f32,
    soft_idx: usize,
    start: usize,
    /// Issue #1077 — the text goes on below the objects beside it.
    cleared: Option<Cleared>,
    strokes_capped: bool,
}

/// Issue #82 — compose the band at `y` (queried `query_h` tall) inside the
/// physical content range `content`. Pure: the caller commits the cursor.
/// `None` when no segment is usable or nothing fit (the caller skips to
/// the next cutout edge). `opens`: the band's first line is the paragraph's,
/// with `number` on it when the paragraph is a list item.
#[allow(clippy::too_many_arguments)]
fn compose_band(
    filler: &LineFiller<'_, '_>,
    soft: &[(usize, usize)],
    mut soft_idx: usize,
    mut start: usize,
    opens: bool,
    number: Option<&LineBox>,
    content: (f32, f32),
    cuts: &[crate::wrap::WrapCutout],
    y: f32,
    query_h: f32,
    min_seg: f32,
) -> Option<Band> {
    let cfg = filler.cfg;
    let (cx0, cx1) = content;
    let rtl = matches!(cfg.base_direction, ShapingDirection::Rtl);
    let all = crate::wrap::segments_for_band(cx0, cx1, cuts, y, y + query_h);
    let full = all.len() == 1 && all[0].x0 <= cx0 && all[0].x1 >= cx1;
    /* Usable segments, in reading order, paired with their index in the
    band's full segment list. */
    let mut usable: Vec<(usize, LineSegment)> = all
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, s)| full || s.width() >= min_seg)
        .collect();
    if rtl {
        usable.reverse();
    }
    let mut band: Vec<(ComposedLine, usize, LineSegment)> = Vec::new();
    let mut ended_paragraph = false;
    let mut cleared = None;
    let mut before = start;
    for (k, &(si, seg)) in usable.iter().enumerate() {
        /* Issue #858 — nothing stands beside a display formula. */
        if !band.is_empty() && (filler.stands_alone(before) || filler.stands_alone(start)) {
            break;
        }
        let (_, hi) = soft[soft_idx];
        /* Issue #807 — where the segment lies along the reading direction,
        from the leading margin. Only a line with the band to itself can run
        past the trailing indent, to a tab stop up to the margin (#808). */
        let base = if rtl { cfg.max_width - seg.x1 } else { seg.x0 };
        let frame = LineFrame {
            base,
            width: seg.width(),
            to_margin: if full {
                cfg.max_width - base
            } else {
                seg.width()
            },
            first: opens && band.is_empty(),
        };
        let (end, line) = if start >= hi {
            /* An empty hard segment (doubled / edge soft break): one
            zero-width placeholder line for the caret. */
            (hi, filler.blank_line(hi, frame))
        } else {
            match filler.fill(start, hi, frame, full, None) {
                Some(fit) => {
                    let end = fit.end;
                    (end, filler.line(start, fit, end < hi))
                }
                None => continue,
            }
        };
        band.push((line, si, seg));
        before = start;
        start = end;
        if start >= hi {
            /* The hard segment is exhausted: the next one (after a U+2028
            soft break) starts on a fresh band, like a line break in Word;
            the paragraph's last one ends the text. */
            soft_idx += 1;
            let clear = match soft.get(soft_idx) {
                Some(&(lo, _)) => {
                    start = lo;
                    /* A page break ends in front of the next line itself. */
                    cfg.breaks.clears_at(hi).filter(|_| lo > hi && !full)
                }
                None => {
                    ended_paragraph = true;
                    None
                }
            };
            /* Issue #1077 — from the first part of the line to the next. */
            if clear == Some(engine::BreakClear::Leading) && k == 0 && usable.len() > 1 {
                continue;
            }
            cleared = clear.map(|clear| Cleared { clear, part: seg });
            break;
        }
    }
    if band.is_empty() {
        return None;
    }
    let last_in_band = band.len() - 1;
    let band_lead = band[0].0.lead;
    let mut room = LineRoom::default();
    let mut laid: Vec<LineBox> = Vec::with_capacity(band.len());
    let mut strokes_capped = false;
    for (k, (composed, si, seg)) in band.into_iter().enumerate() {
        let ComposedLine {
            mut line,
            broke,
            width,
            to_margin,
            last_tab,
            squeezed,
            lead,
            needs: _,
        } = composed;
        let paragraph_last = ended_paragraph && k == last_in_band;
        if squeezed {
            squeeze_line(&mut line, width - lead, cfg, last_tab);
        } else if cfg.alignment == Alignment::Justify && !paragraph_last {
            strokes_capped |= justify_ended_line(&mut line, broke, width - lead, cfg, last_tab);
        }
        room = room.beside(LineRoom::of(cfg, &line, number.filter(|_| k == 0)));
        /* Issue #702 / #808 — see `layout_paragraph`. */
        let hang = hanging_advance(&line, cfg.text, broke, width);
        let inner = text_origin_x(&line, lead, hang, width, cfg.base_direction);
        let left = if rtl && to_margin { 0.0 } else { seg.x0 };
        line.origin = Point { x: left + inner, y };
        /* A band no cutout touched keeps the pre-#82 shape (no segment
        list): only genuinely cut bands carry their ranges. */
        if !full {
            line.segments = all.clone();
            line.segment = si;
        }
        laid.push(line);
    }
    for line in &mut laid {
        room.give(line);
    }
    Some(Band {
        lines: laid,
        lead: band_lead,
        all,
        height: room.height(),
        soft_idx,
        start,
        cleared,
        strokes_capped,
    })
}

/// Issue #460 — [`compose_lines`] over the fragment `range`
/// only (see [`layout_paragraph_fragment`]): every soft-break segment is
/// clipped to the fragment; an empty segment (a blank soft-break line)
/// belongs to it when its byte lies in `range.start ..= range.end`, a
/// non-empty one only by a non-empty overlap. A fragment that ends inside
/// a segment ended at a width break there, so its last line counts as
/// broken (justified like any mid-paragraph line). Issue #760 — only a
/// fragment that starts the paragraph has a first line.
fn compose_fragment(
    cfg: &ParagraphConfig<'_>,
    widths: LineWidths,
    range: std::ops::Range<usize>,
    number: Option<MarkerLead>,
) -> Vec<ComposedLine> {
    if cfg.text.is_empty() {
        return vec![];
    }
    let segments = soft_break_segments(cfg.text);
    /* Issue #706 — the filler holds the WHOLE paragraph's levels; the
    fragment's lines are reordered from them. */
    let filler = LineFiller::new(cfg, number);
    let first_line_index = usize::from(range.start != 0);
    let mut lines: Vec<ComposedLine> = vec![];
    for (lo, hi) in segments {
        let (clo, chi) = if lo == hi {
            if lo < range.start || lo > range.end {
                continue;
            }
            (lo, hi)
        } else {
            let (clo, chi) = (lo.max(range.start), hi.min(range.end));
            if clo >= chi {
                continue;
            }
            (clo, chi)
        };
        let base = first_line_index + lines.len();
        lines.extend(compose_width_lines(
            &filler,
            clo,
            chi,
            widths,
            base,
            chi < hi,
        ));
    }
    lines
}

/// Leading-edge offset applied to one line for `<w:ind w:firstLine>` /
/// `<w:hanging>`.
///
/// **The Golden Rule.** The first-line indent (and the hanging pull-back)
/// apply to the paragraph's absolute first line ONLY — visual index 0.
/// Every continuation line — whether produced by soft wrapping or by an
/// explicit soft break (Shift+Enter, U+2028) — hugs `indent_start` and
/// receives zero first-line offset, mirroring Word / Google Docs. This is
/// a pure function of the visual line index so the rule is unit-testable
/// without shaping a single glyph.
fn first_line_offset_px(line_index: usize, first_line_px: f32, hanging_px: f32) -> f32 {
    if line_index == 0 {
        first_line_px - hanging_px
    } else {
        0.0
    }
}

/// Issue #760 — the width every line of a paragraph is composed, justified
/// and aligned in: ONE resolution for the greedy breaker
/// ([`compose_width_lines`]: the fit test, the soft-hyphen and automatic
/// hyphenation probes, the forced in-word break), justification, the
/// alignment offset and the float-wrap composer's first band. Line `i`
/// (its ABSOLUTE index in the paragraph, soft-break lines counted) is
/// `content − first_line_offset_px(i)`: a `<w:firstLine>` indent narrows
/// the first line, a `<w:hanging>` indent widens it, every later line has
/// the whole content width. Before #760 the breaker filled every line to
/// the content width, so an indented first line overflowed the trailing
/// margin by the indent. Issue #807 — and the tab rules' view of the same
/// line ([`Self::frame`]): a tab starts from the line's own leading edge.
#[derive(Debug, Clone, Copy)]
struct LineWidths {
    /// The content width after the start / end indents.
    content: f32,
    /// The start indent, and the full width up to the trailing margin.
    start: f32,
    margin: f32,
    first_line_px: f32,
    hanging_px: f32,
}

impl LineWidths {
    fn of(cfg: &ParagraphConfig<'_>, content: f32) -> Self {
        LineWidths {
            content,
            start: cfg.indent_start_px,
            margin: cfg.max_width,
            first_line_px: cfg.first_line_indent_px,
            hanging_px: cfg.hanging_indent_px,
        }
    }

    /// The leading-edge offset of line `index` ([`first_line_offset_px`]).
    fn offset(&self, index: usize) -> f32 {
        first_line_offset_px(index, self.first_line_px, self.hanging_px)
    }

    /// The width line `index` is composed in.
    fn avail(&self, index: usize) -> f32 {
        (self.content - self.offset(index)).max(0.0)
    }

    /// Issue #807 — line `index` as the tab rules see it ([`crate::tabs`]).
    fn frame(&self, index: usize) -> LineFrame {
        let base = self.start + self.offset(index);
        LineFrame {
            base,
            width: self.avail(index),
            to_margin: self.margin - base,
            first: index == 0,
        }
    }
}

/// Compose the whole paragraph, every line in its own width. `number` stands
/// on the first one.
fn compose_lines(
    cfg: &ParagraphConfig<'_>,
    widths: LineWidths,
    number: Option<MarkerLead>,
) -> Vec<ComposedLine> {
    if cfg.text.is_empty() {
        return vec![];
    }
    let segments = soft_break_segments(cfg.text);
    let filler = LineFiller::new(cfg, number);

    /* Each U+2028 LINE SEPARATOR (inserted by Shift+Enter) forces a line
    break WITHOUT splitting the paragraph block. Width-break every hard
    segment independently and concatenate (no soft break, the overwhelmingly
    common case: one segment, the whole text). The separator is excluded from
    every segment's byte range (see `soft_break_segments`), so it never
    shapes to a glyph. The line that ends a segment did not wrap, so justify
    leaves it ragged like the paragraph's final line. The key consequence
    for indentation: every line a soft break produces lands at
    visual index `i > 0` in `layout_paragraph`, so `first_line_indent`
    applies to the paragraph's absolute first line only. */
    let mut lines: Vec<ComposedLine> = vec![];
    for (lo, hi) in segments {
        let base = lines.len();
        lines.extend(compose_width_lines(&filler, lo, hi, widths, base, false));
    }
    lines
}

/// Rendered byte-ranges of `text`, split at each U+2028 LINE SEPARATOR
/// (the soft-break character a Shift+Enter inserts). The separator itself
/// is excluded from every range so [`build_line`] never shapes it to a
/// glyph. Always returns at least one range; a trailing or doubled
/// separator yields an empty range so the caret can rest on the blank
/// line it produces. With no separator present the result is the single
/// range `[(0, text.len())]` — the composer's fast path.
///
/// Issue #75 — a U+000C FORM FEED (the reader's `<w:br w:type="page"/>`,
/// and what `Command::InsertPageBreak` types) is a mandatory break too
/// (UAX #14 class BK): the range ends right AFTER it — the FORM FEED
/// stays on the line it ends, because the engine's
/// `compute_page_break_lines` finds the page-break line by the run that
/// covers the FORM FEED byte — and the next range starts behind it.
/// Before this, a mid-paragraph FORM FEED was only a break *opportunity*
/// and the greedy composer happily kept the text after it on the same
/// line, so the page break never fired. A FORM FEED that ends the text
/// adds no empty trailing range: that shape was already a line end, and
/// keeping it byte-identical keeps every pinned FORM FEED fixture.
fn soft_break_segments(text: &str) -> Vec<(usize, usize)> {
    const LINE_SEP: char = '\u{2028}';
    const FORM_FEED: char = '\u{000C}';
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut seg_start = 0_usize;
    for (pos, c) in text.char_indices() {
        match c {
            /* Issue #357 — `<w:cr/>` (U+000D) is the same line break. Issue
            #871 — so is a column break: with nothing behind it, the
            paragraph's mark takes a line of its own, as in Word. */
            LINE_SEP | engine::run_content::CARRIAGE_RETURN | engine::text_input::COLUMN_BREAK => {
                out.push((seg_start, pos));
                seg_start = pos + c.len_utf8();
            }
            FORM_FEED if pos + FORM_FEED.len_utf8() < text.len() => {
                out.push((seg_start, pos + FORM_FEED.len_utf8()));
                seg_start = pos + FORM_FEED.len_utf8();
            }
            _ => {}
        }
    }
    out.push((seg_start, text.len()));
    out
}

/// Greedy width-based line breaking over the byte range `[lo, hi)` of the
/// paragraph: one [`LineFiller::fill`] after the other, each from where the
/// line above ended. An empty range (doubled separators, or a soft break at
/// the very start / end) is one zero-width placeholder line, so the caret
/// can rest on it.
///
/// Issue #703 — a line committed while a segment is being placed (an
/// ordinary wrap, a hyphenation, a forced break inside an over-long word)
/// never defers the rest of that segment to the next one: the next line
/// starts with it and tests it at once. Measured together with the next
/// word, it used to overflow as ONE unbreakable piece and the next word
/// was cut mid-word.
///
/// Issue #760 — every line is filled to ITS width, line `base + k` of the
/// paragraph for the range's `k`-th line: the first line of a first-line-
/// indented paragraph is narrower, a hanging one's wider. `cut`: the range
/// ends inside its hard segment (a fragment, #460), where a line wrapped.
fn compose_width_lines(
    filler: &LineFiller<'_, '_>,
    lo: usize,
    hi: usize,
    widths: LineWidths,
    base: usize,
    cut: bool,
) -> Vec<ComposedLine> {
    if lo >= hi {
        return vec![filler.blank_line(lo, widths.frame(base))];
    }
    let mut lines: Vec<ComposedLine> = vec![];
    let mut start = lo;
    while start < hi {
        let frame = widths.frame(base + lines.len());
        let fit = filler
            .fill(start, hi, frame, true, Some(&lines))
            .unwrap_or_else(|| LineFit::rest(hi, frame));
        let end = fit.end;
        lines.push(filler.line(start, fit, cut || end < hi));
        start = end;
    }
    lines
}

/// Issue #702 — the characters a line's trailing white space is made of:
/// the breaking space separators (a no-break space never ends a line, a
/// tab takes its advance from its stop).
fn is_hanging_space(c: char) -> bool {
    matches!(
        c,
        ' ' | '\u{1680}' | '\u{2000}'..='\u{2006}' | '\u{2008}'..='\u{200A}' | '\u{205F}' | '\u{3000}'
    )
}

/// Issue #702 — the end of the ink of `text[from..to]`: `to` minus the
/// white space the range ends with.
pub(crate) fn ink_end(text: &str, from: usize, to: usize) -> usize {
    from + text[from..to].trim_end_matches(is_hanging_space).len()
}

/// A line holds text that is this much wider than it (layout units). Both
/// widths are sums of single-precision numbers, added up in another order: a
/// table column made exactly as wide as its longest word cut the word.
const FIT_SLACK: f32 = 0.01;

/// Issue #702 — does the segment `[seg_from..b]` (natural width
/// `seg_width`) fit on a line already holding `line_width`? The white space
/// the segment ends with would end the line, where it hangs past the
/// margin: only the segment's INK has to fit. The common case — the whole
/// segment fits — measures nothing more.
pub(crate) fn segment_fits(
    probe: &Probe<'_, '_>,
    line_start: usize,
    max_width: f32,
    line_width: f32,
    seg_from: usize,
    b: usize,
    seg_width: f32,
) -> bool {
    let room = max_width + FIT_SLACK;
    if line_width + seg_width <= room {
        return true;
    }
    let ink = probe.ink_end(seg_from, b);
    if ink == b {
        return false;
    }
    if ink == seg_from {
        /* Nothing but white space: the line's ink does not grow. */
        return true;
    }
    line_width + probe.advance(line_start, seg_from..ink) <= room
}

/// Issue #702 — `(ink end, advance)` of the white space `line` ends with:
/// the byte where it starts and the summed advance of its glyphs.
fn trailing_white_space(line: &LineBox, text: &str) -> (usize, f32) {
    let start = line.source_start as usize;
    let end = line
        .runs
        .iter()
        .map(|r| r.source_range.end as usize)
        .max()
        .unwrap_or(start)
        .max(start);
    let ink = ink_end(text, start, end);
    if ink >= end {
        return (end, 0.0);
    }
    let advance = line
        .runs
        .iter()
        .flat_map(|r| {
            r.glyphs
                .iter()
                .filter(move |g| (r.source_range.start + g.cluster) as usize >= ink)
        })
        .map(|g| g.x_advance)
        .sum();
    (ink, advance)
}

/// Issue #702 — how much of `line`'s trailing white space hangs past the
/// trailing margin of an `avail`-wide line: all of it on a line that
/// wrapped (`broke`), else (the paragraph's last line, a line ended by a
/// soft break — Word aligns the blanks typed there) only what would
/// overflow.
fn hanging_advance(line: &LineBox, text: &str, broke: bool, avail: f32) -> f32 {
    let (_, white) = trailing_white_space(line, text);
    if broke {
        white
    } else {
        (line.width - avail).clamp(0.0, white)
    }
}

/// Issue #706 — the UAX #9 levels of the paragraph, resolved once per
/// composition; every line of it is reordered from them
/// ([`ParagraphBidi::line`]). Text that comes from runs is ordered by what
/// they say ([`SpanFx::order`], issues #852 / #959). A `<w:cr/>` (U+000D) is the
/// model's LINE break, exactly like U+2028: it is classified as the white space
/// U+2028 is (same byte length, so every offset holds), not as the class-B
/// paragraph separator that would end the embeddings and the W / N rules.
pub(crate) fn paragraph_bidi(cfg: &ParagraphConfig<'_>) -> ParagraphBidi {
    bidi_of(cfg.text, cfg.spans, cfg.base_direction)
}

/// [`paragraph_bidi`] of any `text` in `spans`, set in the direction `base`.
fn bidi_of(text: &str, spans: &[StyleSpan], base: ShapingDirection) -> ParagraphBidi {
    const BREAKS: [char; 2] = [
        engine::run_content::CARRIAGE_RETURN,
        engine::text_input::COLUMN_BREAK,
    ];
    let text = match text.contains(BREAKS) {
        true => Cow::Owned(text.replace(BREAKS, " ")),
        false => Cow::Borrowed(text),
    };
    let runs: Vec<(std::ops::Range<usize>, RunOrder)> = spans
        .iter()
        .filter_map(|s| Some((s.start as usize..s.end as usize, s.fx.order?)))
        .collect();
    match runs.is_empty() {
        true => ParagraphBidi::new(&text, base),
        false => ParagraphBidi::of_runs(&text, base, &runs),
    }
}

/// Largest forced-break position in `[start..hard_end]` whose rendered
/// text fits within `max_width` — the line's own width (issue #760,
/// [`LineWidths`]) or issue #82's line segment.
///
/// Issue #703 — only the places a forced break may fall at qualify
/// ([`crate::probe::Stop::cut`]), never an arbitrary character boundary. The
/// widest grapheme prefix that fits is found first; the places are then read
/// off a window shaped a few clusters past it, so a ligature reaching across
/// the candidate is seen whole. When not even the first of them fits, that one
/// is taken so the composer always makes progress (the piece then overflows
/// the line by itself — better than an infinite loop or a split cluster).
///
/// Issue #1160 — one line's worth of text is shaped as a whole
/// ([`Probe::opening`]) and says about where the line is full; the prefixes
/// around that place, each by itself like the line it would make, decide.
/// Issue #1293 — what of a prefix looks as it does in the whole is not shaped
/// again ([`Probe::fits`], [`Probe::cut`]).
///
/// Issue #767 — a stop at or past the end of the segment's INK (an
/// unbreakable piece wider than the line — an in-line picture, one wide
/// glyph — followed only by white space) takes the whole segment: the
/// white space hangs on the overflowing line (#702) instead of opening
/// the next one.
///
/// `line_start` is where the line starts: `start`, but for a word cut behind
/// a tab.
pub(crate) fn char_break_fit_width(
    probe: &Probe<'_, '_>,
    line_start: usize,
    start: usize,
    hard_end: usize,
    max_width: f32,
) -> usize {
    #[cfg(test)]
    if crate::probe::before::AS_BEFORE.get() {
        return long_word_tests::cut_before(probe, line_start, start..hard_end, max_width);
    }
    let cfg = probe.cfg;
    let opening = probe.opening(line_start, start..hard_end, max_width);
    let stops = &opening.stops;
    let guess = opening.within(max_width);
    /* A joined letter at the end of a text can be wider than inside its word,
    by as much as a few of its neighbours: they are tried too. */
    let around = |k: usize| stops.get(k).map_or(opening.range.end, |s| s.at);
    let joined = cfg.text[around(guess.saturating_sub(5))..around(guess)]
        .chars()
        .any(text_pipeline::is_complex_script);
    let back = if joined { 4 } else { 1 };
    let full = first_misfit(stops.len(), guess, back, |k| {
        probe.fits(line_start, &opening, k, max_width)
    });
    let fit = full.checked_sub(1).map_or(start, |k| stops[k].at);
    let overflow_at = around(full);
    let lookahead = grapheme_boundaries(&cfg.text[overflow_at..hard_end])
        .skip(1)
        .take(FORCED_BREAK_LOOKAHEAD)
        .last()
        .unwrap_or(0);
    let at = probe
        .cut(line_start, &opening, fit, overflow_at + lookahead)
        .or(stops.first().map(|s| s.at))
        .unwrap_or(hard_end);
    if at >= probe.ink_end(start, hard_end) {
        hard_end
    } else {
        at
    }
}

/// Issue #1160 — the first of `0..n` that does not fit, `n` when all do.
/// `guess` is about where it is; the `back` in front of it are tried too.
fn first_misfit(n: usize, guess: usize, mut back: usize, fits: impl Fn(usize) -> bool) -> usize {
    let (mut at, mut end) = (guess.min(n), n);
    loop {
        at = at.saturating_sub(back);
        if at == 0 || fits(at - 1) {
            break;
        }
        end = at - 1;
        back *= 2;
    }
    for _ in 0..16 {
        if at == end || !fits(at) {
            return at;
        }
        at += 1;
    }
    /* Characters without a width, any number of them: by halves. */
    while at < end {
        let middle = at + (end - at) / 2;
        match fits(middle) {
            true => at = middle + 1,
            false => end = middle,
        }
    }
    at
}

/// Issue #703 — how many grapheme clusters past the first prefix that
/// does not fit [`char_break_fit_width`] shapes, so a ligature that starts
/// at or before the candidate break is seen whole.
const FORCED_BREAK_LOOKAHEAD: usize = 4;

/// Issue #701 — one piece of a stretch of text: one script class
/// (issues #359 / #104 / #249), one style span, and either no own-piece
/// inline object or exactly one (issues #80 / #357).
#[derive(Clone)]
struct Piece<'o> {
    /// Paragraph-absolute bytes.
    range: std::ops::Range<u32>,
    script: Script,
    complex: bool,
    span: StyleSpan,
    /// The note marker / symbol / positional tab this piece stands for.
    marker: Option<&'o InlineObjectInfo>,
    /// Issue #730 — set when the piece is ONE code of a symbol font no
    /// loaded face answers to (U+F0B7 in Symbol): the Unicode character
    /// it stands for. Shaped on its own like a `<w:sym>`.
    symbol: Option<char>,
}

/// Issue #852 — the script `span`'s text is set in where its characters say
/// `script`. A stretch without a letter (the digits between two Arabic words)
/// says none: in a run marked right-to-left it is Arabic text, so a run that
/// names no font sets it in the default face for Arabic, as a file does that
/// names this face.
fn script_in_run(span: &StyleSpan, script: Script, complex: bool) -> Script {
    let marked = span.fx.order.is_some_and(RunOrder::is_rtl);
    match script {
        Script::Common if marked && span.face_for(complex).font_family.is_none() => Script::Arabic,
        script => script,
    }
}

/// Cut `stretch` (paragraph byte `abs` onwards) into [`Piece`]s, logical
/// order, at every script-class change, style-span boundary and own-piece
/// object. A piece is a unit of FORMATTING; [`shape_stretch`] decides
/// which pieces share a shaping buffer. `lead`: [`shape_stretch`]'s.
fn plan_pieces<'o>(
    fonts: &FontStack,
    stretch: &str,
    abs: u32,
    spans: &[StyleSpan],
    objects: &'o [InlineObjectInfo],
    lead: Option<(Script, bool)>,
) -> Vec<Piece<'o>> {
    let boxes = check_box::next_drawn(stretch, |_| false).is_some();
    let mut out = Vec::new();
    for (srange, script, complex) in segment_by_script_class_in(stretch, lead) {
        let mut cursor = abs + srange.start as u32;
        let seg_end = abs + srange.end as u32;
        while cursor < seg_end {
            let Some(span) = style_at(spans, cursor).cloned() else {
                break;
            };
            let script = script_in_run(&span, script, complex);
            let mut piece_end = span.end.min(seg_end);
            /* Issue #80 — a note marker is its own piece: the U+FFFC
            sentinel shapes as the marker's digits at superscript size,
            never together with the surrounding text. Cut in front of the
            next marker, or clamp this piece to the sentinel when one
            starts right here. */
            let marker = note_marker_at(objects, cursor);
            if marker.is_some() {
                piece_end = piece_end.min(cursor + SENTINEL_LEN);
            } else if let Some(next) = next_note_marker_start(objects, cursor, piece_end) {
                piece_end = next;
            }
            /* Issue #730 — a run set in a symbol font nothing loaded
            answers to: each symbol code is a piece of its own. */
            let mut symbol = None;
            if marker.is_none()
                && let Some(font) = unloaded_symbol_font(fonts, script, span.face_for(complex))
            {
                let lo = (cursor - abs) as usize;
                let (len, mapped) = symbol_piece(&stretch[lo..(piece_end - abs) as usize], font);
                piece_end = cursor + len as u32;
                symbol = mapped;
            } else if marker.is_none() && boxes {
                /* Issue #862 — a check box the run's face does not have is a
                piece of its own, drawn like a legacy form field's. */
                let lo = (cursor - abs) as usize;
                let sf = span.face_for(complex);
                let face = fonts.resolve_detailed(script, sf.font_family, sf.bold, sf.italic);
                let next = check_box::next_drawn(&stretch[lo..], |c| {
                    face.is_none_or(|f| f.face.covers(c))
                })
                .filter(|&(i, _)| lo + i < (piece_end - abs) as usize);
                match next {
                    Some((0, b)) => {
                        piece_end = cursor + b.len_utf8() as u32;
                        symbol = Some(b);
                    }
                    Some((i, _)) => piece_end = cursor + i as u32,
                    None => {}
                }
            }
            out.push(Piece {
                range: cursor..piece_end,
                script,
                complex,
                span,
                marker,
                symbol,
            });
            cursor = piece_end;
        }
    }
    #[cfg(test)]
    CUT_PIECES.set(CUT_PIECES.get() + out.len());
    out
}

/// Issue #701 — one unit of a shaped stretch, logical order.
enum ShapedPiece<'f, 'o> {
    /// A note marker / symbol / positional tab: shaped by its own path.
    Object {
        piece: Piece<'o>,
        resolved: text_pipeline::Resolved<'f>,
    },
    /// A text piece's share of its shaping buffer.
    Text {
        piece: Piece<'o>,
        resolved: text_pipeline::Resolved<'f>,
        /// The piece's bytes moved onto the buffer's cluster boundaries:
        /// a cluster that straddles a seam (a lam-alef ligature over a
        /// colour change, a base and its mark at the default cluster
        /// level) belongs whole to the piece its first byte is in.
        range: std::ops::Range<u32>,
        /// Visual order; `cluster` is a SOURCE byte relative to
        /// `range.start` (the caps / tab map already applied).
        glyphs: Vec<text_pipeline::ShapedGlyph>,
    },
}

/// Issue #701 — THE shaping of a stretch of one direction, shared by
/// [`build_line`] (one BiDi run) and the width probe [`measure_text`] so
/// the two agree glyph for glyph.
///
/// Consecutive text pieces that resolve to the same face at the same size
/// shape as ONE buffer and are split back by cluster
/// ([`shape_group`]): colour, decorations, highlight, faux bold / italic
/// and baseline shift are paint-only, so a seam between them never
/// changes a glyph — the letters of `كتاب` keep their joined (and
/// contextual) forms with the teh red, `لا` still ligates. Where the face
/// or the size really changes, each buffer is shaped with the stretch
/// around it as context (`ShapeContext`), so the Arabic letters on both
/// sides of the seam still take their joining forms. Pieces whose face
/// does not resolve are dropped, as before. Issues #861 / #790 — a
/// character the piece's face does not map comes from another loaded face,
/// else paints the visible stand-in; it never stays an empty gap
/// ([`crate::glyph_fallback`]).
///
/// `lead` is the script class of the neutral characters the stretch starts
/// with when it is cut out of a longer one (issue #997, [`crate::probe`]).
fn shape_stretch<'f, 'o>(
    fonts: &'f FontStack,
    stretch: &str,
    abs: u32,
    spans: &[StyleSpan],
    objects: &'o [InlineObjectInfo],
    direction: ShapingDirection,
    lead: Option<(Script, bool)>,
) -> Vec<ShapedPiece<'f, 'o>> {
    let pieces = plan_pieces(fonts, stretch, abs, spans, objects, lead);
    let resolved: Vec<Option<(text_pipeline::Resolved<'f>, f32)>> = pieces
        .iter()
        .map(|p| {
            let sf = p.span.face_for(p.complex);
            text_face(fonts, p.script, sf.font_family, sf.bold, sf.italic).map(|r| (r, sf.px_size))
        })
        .collect();
    /* The shaping inputs of a text piece: script class (one buffer never
    mixes scripts), face and size. Everything else on a span is paint. */
    let key = |k: usize| {
        let (r, px) = resolved[k].as_ref()?;
        (pieces[k].marker.is_none() && pieces[k].symbol.is_none()).then_some((
            pieces[k].script,
            pieces[k].complex,
            r.id,
            *px,
        ))
    };
    /* Shape every group of consecutive pieces sharing a key; a piece
    with no face, or an object, is a group of its own. */
    let mut shaped: Vec<Option<(std::ops::Range<u32>, Vec<text_pipeline::ShapedGlyph>)>> =
        Vec::with_capacity(pieces.len());
    let mut i = 0;
    while i < pieces.len() {
        let (Some(group_key), Some((first, px_size))) = (key(i), resolved[i]) else {
            shaped.push(None);
            i += 1;
            continue;
        };
        let mut j = i + 1;
        while j < pieces.len() && key(j) == Some(group_key) {
            j += 1;
        }
        let shape =
            |j: usize| shape_group(first.face, stretch, abs, &pieces[i..j], px_size, direction);
        let mut group = shape(j);
        /* Issue #857 — a glyph over the place hidden text was taken out of
        would stand for text on both sides of it: the piece behind the seam
        then opens a buffer of its own. */
        while let Some(k) = pieces[i..j].iter().zip(&group).position(|(p, (range, _))| {
            let behind_seam = p.span.fx.seam && p.range.start == p.span.start;
            behind_seam && range.start != p.range.start
        }) {
            j = i + k;
            group = shape(j);
        }
        /* Issue #1293 — letters join across the border of two buffers, and
        neither of them says so. */
        let border = (pieces[i].range.start - abs) as usize;
        if let Some(letter) = text_pipeline::joined_across(stretch, border) {
            for (range, glyphs) in &mut group {
                let at = |g: &text_pipeline::ShapedGlyph| (range.start - abs + g.cluster) as usize;
                let apart = glyphs.iter_mut().filter(|g| at(g) <= letter);
                apart.for_each(text_pipeline::ShapedGlyph::no_clean_cut);
            }
        }
        shaped.extend(group.into_iter().map(Some));
        i = j;
    }
    let mut out: Vec<ShapedPiece<'f, 'o>> = Vec::with_capacity(pieces.len());
    for ((piece, resolved), shaped) in pieces.into_iter().zip(resolved).zip(shaped) {
        let Some((resolved, px_size)) = resolved else {
            continue;
        };
        match shaped {
            None if piece.marker.is_some() || piece.symbol.is_some() => {
                out.push(ShapedPiece::Object { piece, resolved });
            }
            None => {}
            Some((range, _)) if range.is_empty() => {}
            /* Issues #861 / #790 — characters the face does not map, and
            emoji: the piece is cut there and every cluster gets a visible
            glyph. */
            Some((range, glyphs))
                if needs_filling(
                    &stretch[(range.start - abs) as usize..(range.end - abs) as usize],
                    &glyphs,
                ) =>
            {
                let sf = piece.span.face_for(piece.complex);
                let ctx = GapContext {
                    fonts,
                    stretch,
                    abs,
                    px_size,
                    direction,
                    bold: sf.bold,
                    italic: sf.italic,
                    caps: piece.span.caps_transform,
                    apart: crate::char_fx::stands_apart(&piece.span.fx, piece.complex),
                    unkerned: crate::char_fx::unkerned(&piece.span.fx, piece.complex),
                    formula: None,
                    name_missing: true,
                };
                let text = ShapedText {
                    resolved,
                    range,
                    glyphs,
                };
                out.extend(
                    fill_gaps(&ctx, text)
                        .into_iter()
                        .map(|part| ShapedPiece::Text {
                            piece: piece.clone(),
                            resolved: part.resolved,
                            range: part.range,
                            glyphs: part.glyphs,
                        }),
                );
            }
            Some((range, glyphs)) => out.push(ShapedPiece::Text {
                piece,
                resolved,
                range,
                glyphs,
            }),
        }
    }
    /* Issue #855 — character spacing and scale, over the glyphs of every
    face the text ended up in. */
    for shaped in &mut out {
        if let ShapedPiece::Text {
            piece,
            range,
            glyphs,
            ..
        } = shaped
        {
            crate::char_fx::space_and_scale(glyphs, &piece.span.fx, direction);
            /* Issue #1189 — the room a small text over the word asks for. */
            if let Some(room) = &piece.span.fx.guide {
                crate::guide::make_room(glyphs, range.start, room);
            }
        }
    }
    out
}

#[cfg(test)]
thread_local! {
    /// Issue #1160 — how many glyphs [`shape_group`] has shaped: what a
    /// layout costs, whatever the machine.
    pub(crate) static SHAPED_GLYPHS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Issue #1287 — and how many pieces of one formatting [`plan_pieces`]
    /// has cut: what a layout costs whose formatting changes often.
    pub(crate) static CUT_PIECES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Issue #701 — shape `members` (consecutive text pieces of `stretch`
/// sharing face and size) as one buffer with the rest of the stretch as
/// context, then hand every member its glyphs: those whose cluster starts
/// in its bytes. Returns one `(range, glyphs)` per member, in order —
/// `range` empty when a neighbour's cluster swallowed the whole piece.
///
/// Clusters are monotone in the visual stream (HarfBuzz's monotone
/// cluster levels), so each member's glyphs are one contiguous slice of
/// it. When a seam falls INSIDE a grapheme cluster (a haraka painted in
/// another colour than its letter) the buffer is shaped at character
/// cluster level, which keeps the mark's glyph in a cluster of its own —
/// same glyphs and positions, so the mark keeps its colour AND its
/// attachment.
fn shape_group(
    face: &text_pipeline::LoadedFont,
    stretch: &str,
    abs: u32,
    members: &[Piece<'_>],
    px_size: f32,
    direction: ShapingDirection,
) -> Vec<(std::ops::Range<u32>, Vec<text_pipeline::ShapedGlyph>)> {
    let (Some(first), Some(last)) = (members.first(), members.last()) else {
        return Vec::new();
    };
    let g_start = (first.range.start - abs) as usize;
    let g_end = (last.range.end - abs) as usize;
    let raw = &stretch[g_start..g_end];
    /* L1.3 (#4) — two shape-time substitutions, per piece:
    * `caps_transform` upper-cases the slice. Byte-length changes (German
      `ß → SS`, ligature `ﬁ → FI`, etc.) are handled via
      `transform_for_shape`'s per-byte transformed→source map, so glyph
      clusters land on source char boundaries downstream.
    * U+0009 TAB → U+0020 SPACE keeps the tab anchor in `para.text` for
      the writer while giving the shaper a non-`.notdef` glyph. */
    let (text, map): (Cow<'_, str>, Option<Vec<u32>>) =
        if members.iter().any(|p| p.span.caps_transform) {
            let mut text = String::with_capacity(raw.len());
            let mut map: Vec<u32> = Vec::with_capacity(raw.len());
            for p in members {
                let lo = (p.range.start - abs) as usize;
                let src = &stretch[lo..(p.range.end - abs) as usize];
                let (piece_text, piece_map) =
                    transform_for_shape(src, p.span.caps_transform, src.contains('\u{0009}'));
                let off = (lo - g_start) as u32;
                match piece_map {
                    Some(m) => map.extend(m.iter().map(|b| b + off)),
                    None => map.extend((0..piece_text.len() as u32).map(|b| b + off)),
                }
                text.push_str(&piece_text);
            }
            (Cow::Owned(text), Some(map))
        } else {
            transform_for_shape(raw, false, raw.contains('\u{0009}'))
        };
    let seam_in_grapheme = members[1..].iter().any(|p| {
        stretch[(p.range.start - abs) as usize..]
            .chars()
            .next()
            .is_some_and(text_pipeline::continues_cluster)
    });
    /* Issues #855 / #912 — the bytes of `text` whose letters stand apart,
    and those whose pairs are not kerned. */
    let in_text = |byte: u32| {
        let src = byte - abs - g_start as u32;
        map.as_deref()
            .map_or(src, |m| m.partition_point(|&s| s < src) as u32)
    };
    let bytes_of = |are: fn(&crate::boxes::SpanFx, bool) -> bool| -> Vec<std::ops::Range<u32>> {
        let mut out: Vec<std::ops::Range<u32>> = Vec::new();
        for p in members.iter().filter(|p| are(&p.span.fx, p.complex)) {
            let bytes = in_text(p.range.start)..in_text(p.range.end);
            match out.last_mut() {
                Some(last) if last.end == bytes.start => last.end = bytes.end,
                _ => out.push(bytes),
            }
        }
        out
    };
    let apart = bytes_of(crate::char_fx::stands_apart);
    let unkerned = bytes_of(crate::char_fx::unkerned);
    let context = text_pipeline::ShapeContext {
        pre: &stretch[..g_start],
        post: &stretch[g_end..],
        mark_clusters: seam_in_grapheme,
        no_ligatures: &apart,
        no_kerning: &unkerned,
    };
    let mut shaped = text_pipeline::shape_text_in_context(face, &text, direction, px_size, context);
    #[cfg(test)]
    SHAPED_GLYPHS.set(SHAPED_GLYPHS.get() + shaped.glyphs.len());
    /* Source cluster of every glyph, relative to the group start. */
    let src_cluster = |g: &text_pipeline::ShapedGlyph| -> u32 {
        match map.as_deref() {
            Some(m) => m
                .get(g.cluster as usize)
                .copied()
                .unwrap_or(raw.len() as u32),
            None => g.cluster,
        }
    };
    crate::break_rules::drop_inert_advances(&mut shaped.glyphs, raw, src_cluster);
    let mut starts: Vec<u32> = shaped.glyphs.iter().map(src_cluster).collect();
    starts.sort_unstable();
    starts.dedup();
    /* Member k owns the clusters from the first one at or past its own
    start up to the next member's. */
    let len = raw.len() as u32;
    let bounds: Vec<u32> = members
        .iter()
        .enumerate()
        .map(|(k, p)| {
            if k == 0 {
                return 0;
            }
            let seam = p.range.start - abs - g_start as u32;
            starts
                .get(starts.partition_point(|&c| c < seam))
                .copied()
                .unwrap_or(len)
        })
        .chain(std::iter::once(len))
        .collect();
    let mut out: Vec<(std::ops::Range<u32>, Vec<text_pipeline::ShapedGlyph>)> = bounds
        .windows(2)
        .map(|w| {
            let base = abs + g_start as u32;
            (base + w[0]..base + w[1], Vec::new())
        })
        .collect();
    for g in &shaped.glyphs {
        let c = src_cluster(g);
        /* The member whose bytes hold the cluster: bounds are sorted. */
        let k = bounds[1..].partition_point(|&b| b <= c).min(out.len() - 1);
        let lo = bounds[k];
        out[k].1.push(text_pipeline::ShapedGlyph {
            cluster: c - lo,
            ..g.clone()
        });
    }
    out
}

/// Shape one logical byte range into a [`LineBox`]. Reorders the slice from
/// the paragraph's UAX #9 levels (issue #706, [`ParagraphBidi::line`]) and
/// shapes each visual run with its resolved direction through
/// [`shape_stretch`]: one [`VisualRun`] per formatting piece, in visual
/// order. Geometry (`origin`/`baseline`/`height`) is left zeroed for
/// [`layout_paragraph`] to fill.
pub(crate) fn build_line(
    cfg: &ParagraphConfig<'_>,
    para_bidi: &ParagraphBidi,
    start: usize,
    end: usize,
) -> LineBox {
    let own = RunInputs {
        fonts: cfg.fonts,
        spans: cfg.spans,
        inline_objects: cfg.inline_objects,
    };
    let bidi = para_bidi.line(cfg.text, start..end);
    let runs = line_runs(&own, &cfg.text[start..end], start, &bidi);
    LineBox {
        width: line_advance(&runs),
        origin: Point::default(),
        baseline: 0.0,
        height: 0.0,
        spare: 0.0,
        runs: runs.into(),
        alignment: cfg.alignment,
        /* The line's source offset — load-bearing when the range is empty
        (a soft-break placeholder line) and `runs` carries no byte info. */
        source_start: start as u32,
        segments: Vec::new(),
        segment: 0,
        hyphen: crate::boxes::LineHyphen::None,
    }
}

/// Issue #1189 — `text` on a line of its own, in the looks `spans` and the
/// direction `around`: its baseline and height are the caller's.
pub(crate) fn set_line(
    fonts: &FontStack,
    text: &str,
    spans: &[StyleSpan],
    around: ShapingDirection,
) -> LineBox {
    let own = RunInputs {
        fonts,
        spans,
        inline_objects: &[],
    };
    let order = bidi_of(text, spans, around).line(text, 0..text.len());
    let runs = line_runs(&own, text, 0, &order);
    LineBox {
        width: line_advance(&runs),
        origin: Point::default(),
        baseline: 0.0,
        height: 0.0,
        spare: 0.0,
        runs: runs.into(),
        alignment: Alignment::Start,
        source_start: 0,
        segments: Vec::new(),
        segment: 0,
        hyphen: crate::boxes::LineHyphen::None,
    }
}

/// Issue #1189 — the width of the narrowest line of `cfg`'s paragraph that has
/// its band to itself.
pub(crate) fn narrowest_line(cfg: &ParagraphConfig<'_>) -> f32 {
    let content = (cfg.max_width - cfg.indent_start_px - cfg.indent_end_px).max(0.0);
    let widths = LineWidths::of(cfg, content);
    widths.avail(0).min(widths.avail(1))
}

/// What the runs of a line are made from, beside its text.
struct RunInputs<'a> {
    fonts: &'a FontStack,
    spans: &'a [StyleSpan],
    inline_objects: &'a [InlineObjectInfo],
}

/// The runs of `line_text`, which starts at byte `start` of its paragraph,
/// from left to right.
fn line_runs(
    cfg: &RunInputs<'_>,
    line_text: &str,
    start: usize,
    bidi: &text_pipeline::BidiAnalysis,
) -> Vec<VisualRun> {
    let mut runs: Vec<VisualRun> = Vec::new();
    for brun in &bidi.visual_runs {
        let brun_text = &line_text[brun.range.clone()];
        let brun_abs = (start + brun.range.start) as u32;

        /* Shaped in logical order; an RTL run reads right to left, so its
        pieces are emitted in reverse. */
        let mut shaped = shape_stretch(
            cfg.fonts,
            brun_text,
            brun_abs,
            cfg.spans,
            cfg.inline_objects,
            brun.direction,
            None,
        );
        if matches!(brun.direction, ShapingDirection::Rtl) {
            shaped.reverse();
        }

        for unit in shaped {
            let (piece, resolved, text_glyphs) = match unit {
                ShapedPiece::Object { piece, resolved } => (piece, resolved, None),
                ShapedPiece::Text {
                    piece,
                    resolved,
                    range,
                    glyphs,
                } => (piece, resolved, Some((range, glyphs))),
            };
            let span = &piece.span;
            let sf = span.face_for(piece.complex);
            let marker = piece.marker;
            let resolved = match marker.map(|m| &m.kind) {
                Some(InlineObjectInfoKind::Symbol { font, .. }) => {
                    symbol_font(cfg.fonts, font, sf, resolved)
                }
                _ => resolved,
            };
            let sf = SpanFace {
                baseline_shift_px: script_shift(
                    sf.baseline_shift_px,
                    sf.px_size.max(span.fx.capital_px),
                    cfg.fonts,
                    &resolved,
                ),
                ..sf
            };
            let (font_id, face, synth) = (resolved.id, resolved.face, resolved.synthesis);
            /* Issue #329 — a substituted family's line metrics may come
            from the original's metric clone (`FontLinePitch`). */
            let metrics_font = resolved.metrics_id.map(str::to_string);
            let piece_range = piece.range.clone();
            let form_box = match marker.map(|m| &m.kind) {
                Some(InlineObjectInfoKind::FormBox { checked, size_px }) => Some((
                    check_box::form_box_char(*checked),
                    form_box_measure(*size_px, sf.px_size),
                    0.0,
                )),
                Some(InlineObjectInfoKind::Symbol { text, .. }) => text
                    .chars()
                    .next()
                    .and_then(|c| drawn_box(face, c))
                    .map(|c| character_box(c, sf.px_size)),
                Some(_) => None,
                None => piece
                    .symbol
                    .and_then(|c| drawn_box(face, c))
                    .map(|c| character_box(c, sf.px_size)),
            };
            if let Some((reads_as, (px_size, x_advance), x_offset)) = form_box {
                /* Issue #1288 — a box that stands in the text itself has the
                line of any other sign its font lacks. MS Gothic has it: the
                box of a content control. */
                let text = line_text.get(piece_range.start as usize - start..);
                let text = text.unwrap_or_default();
                let typed = piece.symbol.is_some_and(|c| text.starts_with(c));
                let metrics_font = match typed && metrics_font.as_deref() != Some("MS Gothic") {
                    true => Some(crate::glyph_fallback::SIGNS.to_string()),
                    false => metrics_font,
                };
                runs.push(VisualRun {
                    glyphs: vec![PositionedGlyph {
                        x_advance,
                        x_offset,
                        ..PositionedGlyph::placeholder()
                    }],
                    font: font_id.clone(),
                    direction: brun.direction,
                    source_range: piece_range,
                    attrs: TextAttrs {
                        px_size,
                        color: span.color,
                        faux_bold: false,
                        faux_italic: false,
                        underline: span.underline,
                        strike: span.strike,
                        bg_color: span.bg_color,
                        baseline_shift_px: sf.baseline_shift_px + span.fx.raise_px,
                        fx: span.fx.only_raised(),
                    },
                    metrics_font,
                    reads_as: Some(ReadsAs::Symbol(reads_as)),
                    math: None,
                });
                continue;
            }
            if let Some(mapped) = piece.symbol {
                /* Issue #730 — one symbol code of a run in a symbol font
                that is not loaded: the Unicode character it stands for,
                from the face covering it (else the visible stand-in),
                exactly as a `<w:sym>`. */
                let reads_as = mapped.to_string();
                let (sym_id, sym_face, sym_text) =
                    symbol_face(cfg.fonts, &reads_as, (font_id, face));
                runs.push(VisualRun {
                    metrics_font: borrowed_metrics(&resolved, sym_id),
                    ..shape_symbol(
                        sym_face,
                        sym_id.clone(),
                        &sym_text,
                        brun.direction,
                        span,
                        sf,
                        synth.faux_bold,
                        synth.faux_italic,
                        piece_range,
                        mapped,
                    )
                });
                continue;
            }
            if let Some(info) = marker
                && let InlineObjectInfoKind::NoteMarker { text, anchor } = &info.kind
            {
                let (mark_id, mark_face, drawn) = symbol_face(cfg.fonts, text, (font_id, face));
                runs.push(VisualRun {
                    metrics_font: borrowed_metrics(&resolved, mark_id),
                    ..shape_note_marker(
                        mark_face,
                        mark_id.clone(),
                        text,
                        &drawn,
                        *anchor,
                        brun.direction,
                        span,
                        sf,
                        synth.faux_bold,
                        synth.faux_italic,
                        piece_range,
                    )
                });
                continue;
            }
            if let Some(info) = marker
                && let InlineObjectInfoKind::Symbol { text, .. } = &info.kind
            {
                let (sym_id, sym_face, sym_text) = symbol_face(cfg.fonts, text, (font_id, face));
                runs.push(VisualRun {
                    metrics_font: borrowed_metrics(&resolved, sym_id),
                    ..shape_symbol(
                        sym_face,
                        sym_id.clone(),
                        &sym_text,
                        brun.direction,
                        span,
                        sf,
                        synth.faux_bold,
                        synth.faux_italic,
                        piece_range,
                        text.chars()
                            .next()
                            .unwrap_or(engine::run_content::UNKNOWN_SYMBOL),
                    )
                });
                continue;
            }
            let math = match marker.map(|m| &m.kind) {
                Some(InlineObjectInfoKind::Math(math)) => Some(math),
                _ => None,
            };
            if let Some(info) = marker
                && let InlineObjectInfoKind::FormText { text } = &info.kind
                && !text.is_empty()
            {
                runs.extend(entry_runs(
                    cfg.fonts,
                    text,
                    span,
                    brun.direction,
                    piece_range,
                ));
                continue;
            }
            if let Some(info) = marker
                && (math.is_some()
                    || matches!(
                        info.kind,
                        InlineObjectInfoKind::PositionalTab { .. }
                            | InlineObjectInfoKind::FormText { .. }
                    ))
            {
                /* Issue #357 — a positional tab: one glyph that draws
                nothing (id 0 is never painted) and takes its advance
                (and leader) from the tab pass (`crate::tabs`). Issue #858 — a
                formula: the same, as wide as its box. A list without an entry
                to show is still a place for the caret. */
                runs.push(VisualRun {
                    glyphs: vec![PositionedGlyph {
                        id: 0,
                        cluster: 0,
                        x_advance: math.map_or(0.0, |m| m.width),
                        y_advance: 0.0,
                        x_offset: 0.0,
                        y_offset: 0.0,
                        synthetic: false,
                        inline_picture: None,
                        inline_footnote_marker: None,
                        inline_note_anchor: None,
                        inline_object_height: 0.0,
                        float: None,
                        leader: None,
                    }],
                    font: font_id.clone(),
                    direction: brun.direction,
                    source_range: piece_range,
                    attrs: TextAttrs {
                        px_size: sf.px_size,
                        color: span.color,
                        faux_bold: synth.faux_bold,
                        faux_italic: synth.faux_italic,
                        underline: span.underline,
                        strike: span.strike,
                        bg_color: span.bg_color,
                        baseline_shift_px: sf.baseline_shift_px + span.fx.raise_px,
                        fx: span.fx.only_raised(),
                    },
                    metrics_font: metrics_font.clone(),
                    reads_as: None,
                    math: math.cloned(),
                });
                continue;
            }
            let Some((range, shaped_glyphs)) = text_glyphs else {
                continue;
            };
            let glyphs: Vec<PositionedGlyph> = shaped_glyphs
                .iter()
                .map(|g| {
                    /* Phase 7 — paragraph-absolute byte offset of this
                    glyph's cluster (`shape_group` already mapped caps /
                    tab substitutions back to source bytes, so the cluster
                    lands on a UTF-8 char boundary in the original text).
                    A glyph sitting on the U+FFFC sentinel of an inline
                    object has its advance overridden to the object's
                    reserved width and its `inline_object_id` set so the
                    renderer paints the bitmap instead of the placeholder
                    glyph. */
                    let cluster_src = g.cluster;
                    let abs_cluster = range.start + cluster_src;
                    /* Note markers never reach this path (they are
                    their own piece above), so only image anchors
                    (inline or floating) override the glyph. */
                    let info = sentinel_object(cfg.inline_objects, abs_cluster);
                    let (picture, float) = match info.map(|i| &i.kind) {
                        Some(InlineObjectInfoKind::Image { picture, .. }) => {
                            (Some(picture.clone()), None)
                        }
                        /* Issue #69 — a floating object's sentinel: the
                        glyph reserves NO width and grows NO line; the
                        payload rides to the paginator, which positions
                        the object against its reference frame. */
                        Some(InlineObjectInfoKind::FloatingImage {
                            picture,
                            spec,
                            wrap,
                        }) => (
                            None,
                            Some(Box::new(crate::boxes::FloatGlyph {
                                rel_id: picture.media_key().unwrap_or_default().to_string(),
                                width: info.map_or(0.0, |i| i.width_px),
                                height: info.map_or(0.0, |i| i.height_px),
                                framing: picture.framing(),
                                spec: *spec,
                                wrap: wrap.clone(),
                                text_box: None,
                                drawing: picture.drawing().cloned(),
                            })),
                        ),
                        /* Issue #83 — a text box rides the float path;
                        an in-line one also reserves its extent below. */
                        Some(InlineObjectInfoKind::TextBox {
                            spec,
                            wrap,
                            text_box,
                            drawing,
                            size,
                            ..
                        }) => (
                            None,
                            Some(Box::new(crate::boxes::FloatGlyph {
                                rel_id: String::new(),
                                width: size.width,
                                height: size.height,
                                framing: engine::ImageFraming::default(),
                                spec: *spec,
                                wrap: wrap.clone(),
                                text_box: Some(text_box.clone()),
                                drawing: drawing.clone(),
                            })),
                        ),
                        _ => (None, None),
                    };
                    /* `is_float` ⇒ the glyph reserves nothing; an in-line
                    text box is a float that still reserves its box. */
                    let is_float = info.is_some_and(|i| is_floating(&i.kind));
                    let (x_offset, y_offset) = match info.map(|i| &i.kind) {
                        Some(
                            InlineObjectInfoKind::Image { foot, .. }
                            | InlineObjectInfoKind::TextBox { foot, .. },
                        ) => (foot.x, foot.y),
                        _ => (g.x_offset, g.y_offset),
                    };
                    PositionedGlyph {
                        id: g.glyph_id as u16,
                        cluster: cluster_src,
                        x_advance: text_glyph_advance(info, g.x_advance),
                        y_advance: g.y_advance,
                        x_offset,
                        y_offset,
                        synthetic: false,
                        inline_picture: picture,
                        inline_footnote_marker: None,
                        inline_note_anchor: None,
                        inline_object_height: if is_float {
                            0.0
                        } else {
                            info.map_or(0.0, |i| i.height_px)
                        },
                        float,
                        leader: None,
                    }
                })
                .collect();
            runs.push(VisualRun {
                glyphs,
                font: font_id.clone(),
                direction: brun.direction,
                source_range: range,
                attrs: TextAttrs {
                    px_size: sf.px_size,
                    color: span.color,
                    faux_bold: synth.faux_bold,
                    faux_italic: synth.faux_italic,
                    underline: span.underline,
                    strike: span.strike,
                    bg_color: span.bg_color,
                    baseline_shift_px: sf.baseline_shift_px + span.fx.raise_px,
                    fx: span.fx,
                },
                metrics_font: metrics_font.clone(),
                reads_as: None,
                math: None,
            });
        }
    }
    runs
}

/// The characters `text` a note's mark or a symbol shows, in the look of `span`.
/// Digits and letters are direction-neutral: shaped left to right, "12" never
/// comes out as "21" inside an RTL run. Their pairs are kerned where those of
/// the text are (issue #912: Word sets the 11 of a note at its plain width).
fn shape_mark(
    face: &text_pipeline::LoadedFont,
    text: &str,
    span: &StyleSpan,
    px_size: f32,
) -> text_pipeline::ShapedRun {
    let unkerned = span.fx.unkerned.then_some(0..text.len() as u32);
    let context = text_pipeline::ShapeContext {
        no_kerning: unkerned.as_slice(),
        ..Default::default()
    };
    text_pipeline::shape_text_in_context(face, text, ShapingDirection::Ltr, px_size, context)
}

/// Issue #80 — shape a note marker (`"1"`, `"iv"`, …) into one
/// [`VisualRun`] standing in for its U+FFFC anchor. Its size and its height
/// above the line are the run's, like any text's (issue #1115: Word raises it
/// through the character style "Footnote Reference"). Every glyph maps to
/// cluster 0 (the sentinel's byte); the first carries the marker metadata
/// and the rest are `synthetic` so caret / hit-test slot emission sees
/// ONE stop for the whole mark (exactly the Kashida rule). An empty
/// marker (custom mark follows) still yields one zero-advance carrier
/// glyph so the paginator can find the anchor. `drawn` is what the face
/// shapes for `text` ([`symbol_face`]).
#[allow(clippy::too_many_arguments)]
fn shape_note_marker(
    face: &text_pipeline::LoadedFont,
    font_id: String,
    text: &str,
    drawn: &str,
    anchor: Option<engine::NoteAnchor>,
    direction: ShapingDirection,
    span: &StyleSpan,
    sf: SpanFace<'_>,
    faux_bold: bool,
    faux_italic: bool,
    source_range: std::ops::Range<u32>,
) -> VisualRun {
    let mut glyphs: Vec<PositionedGlyph> = Vec::new();
    if !drawn.is_empty() {
        let shaped = shape_mark(face, drawn, span, sf.px_size);
        for g in &shaped.glyphs {
            glyphs.push(PositionedGlyph {
                id: g.glyph_id as u16,
                cluster: 0,
                x_advance: g.x_advance,
                y_advance: g.y_advance,
                x_offset: g.x_offset,
                y_offset: g.y_offset,
                synthetic: !glyphs.is_empty(),
                inline_picture: None,
                inline_footnote_marker: None,
                inline_note_anchor: None,
                inline_object_height: 0.0,
                float: None,
                leader: None,
            });
        }
    }
    if glyphs.is_empty() {
        glyphs.push(PositionedGlyph {
            id: 0,
            cluster: 0,
            x_advance: 0.0,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: None,
            leader: None,
        });
    }
    if let Some(first) = glyphs.first_mut() {
        first.inline_footnote_marker = Some(text.to_string());
        first.inline_note_anchor = anchor;
    }
    VisualRun {
        glyphs,
        font: font_id,
        direction,
        source_range,
        attrs: TextAttrs {
            px_size: sf.px_size,
            color: span.color,
            faux_bold,
            faux_italic,
            underline: span.underline,
            strike: span.strike,
            bg_color: span.bg_color,
            baseline_shift_px: sf.baseline_shift_px + span.fx.raise_px,
            fx: span.fx.only_raised(),
        },
        metrics_font: None,
        reads_as: None,
        math: None,
    }
}

/// Issue #357 — shape a `<w:sym>` (its Unicode equivalent `text`) into one
/// [`VisualRun`] standing in for its U+FFFC anchor, at the run's own size
/// and baseline. Like a note marker: every glyph maps to cluster 0, the
/// first is the caret stop and the rest are `synthetic`; an empty shape
/// yields one zero-advance carrier glyph. `reads_as` is the character the
/// symbol stands for (the stand-in a face may draw in its place is not it):
/// [`VisualRun::reads_as`], what PDF text extraction returns.
#[allow(clippy::too_many_arguments)]
fn shape_symbol(
    face: &text_pipeline::LoadedFont,
    font_id: String,
    text: &str,
    direction: ShapingDirection,
    span: &StyleSpan,
    sf: SpanFace<'_>,
    faux_bold: bool,
    faux_italic: bool,
    source_range: std::ops::Range<u32>,
    reads_as: char,
) -> VisualRun {
    let shaped = shape_text(face, text, ShapingDirection::Ltr, sf.px_size);
    let mut glyphs: Vec<PositionedGlyph> = shaped
        .glyphs
        .iter()
        .enumerate()
        .map(|(i, g)| PositionedGlyph {
            id: g.glyph_id as u16,
            cluster: 0,
            x_advance: g.x_advance,
            y_advance: g.y_advance,
            x_offset: g.x_offset,
            y_offset: g.y_offset,
            synthetic: i > 0,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: None,
            leader: None,
        })
        .collect();
    if glyphs.is_empty() {
        glyphs.push(PositionedGlyph {
            id: 0,
            cluster: 0,
            x_advance: 0.0,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: None,
            leader: None,
        });
    }
    VisualRun {
        glyphs,
        font: font_id,
        direction,
        source_range,
        attrs: TextAttrs {
            px_size: sf.px_size,
            color: span.color,
            faux_bold,
            faux_italic,
            underline: span.underline,
            strike: span.strike,
            bg_color: span.bg_color,
            baseline_shift_px: sf.baseline_shift_px + span.fx.raise_px,
            fx: span.fx.only_raised(),
        },
        metrics_font: None,
        reads_as: Some(ReadsAs::Symbol(reads_as)),
        math: None,
    }
}

/// Issues #275 / #1014 — the shown entry of a legacy drop-down, which stands
/// in for its U+FFFC anchor. It is set like any text in the formatting `span`
/// and in a line of the direction `around`: every script in its own face, a
/// mixed one in its reading order. Yet it is ONE object: its runs all have the
/// anchor's bytes, with one caret stop, at the edge a reader comes from, and
/// each says on its first glyph what it spells
/// ([`PositionedGlyph::inline_footnote_marker`], where the PDF text layer reads
/// what an object's glyphs spell).
fn entry_runs(
    fonts: &FontStack,
    text: &str,
    span: &StyleSpan,
    around: ShapingDirection,
    anchor: std::ops::Range<u32>,
) -> Vec<VisualRun> {
    let spans = [StyleSpan {
        start: 0,
        end: text.len() as u32,
        ..span.clone()
    }];
    let own = RunInputs {
        fonts,
        spans: &spans,
        inline_objects: &[],
    };
    let order = bidi_of(text, &spans, around).line(text, 0..text.len());
    let mut runs = line_runs(&own, text, 0, &order);
    runs.retain(|run| !run.glyphs.is_empty());
    for run in &mut runs {
        let spells = run.source_range.start as usize..run.source_range.end as usize;
        for glyph in &mut run.glyphs {
            glyph.cluster = 0;
            glyph.synthetic = true;
        }
        run.glyphs[0].inline_footnote_marker = text.get(spells).map(str::to_string);
        run.direction = around;
        run.source_range = anchor.clone();
    }
    let stop = match around {
        ShapingDirection::Ltr => runs.first_mut().and_then(|r| r.glyphs.first_mut()),
        ShapingDirection::Rtl => runs.last_mut().and_then(|r| r.glyphs.last_mut()),
    };
    if let Some(glyph) = stop {
        glyph.synthetic = false;
    }
    runs
}

/// Sum of every glyph advance across a line's runs.
pub(crate) fn line_advance(runs: &[VisualRun]) -> f32 {
    runs.iter()
        .flat_map(|r| &r.glyphs)
        .map(|g| g.x_advance)
        .sum()
}

/// L1.3 (#4) — apply caps and/or tab-to-space substitution to `src`,
/// returning the transformed text plus an optional per-byte
/// transformed→source map.
///
/// The shaper reports cluster offsets relative to the slice it was
/// handed; when caps expands a character to a multi-byte run (German
/// `ß → SS`, Latin ligatures `ﬁ → FI`, etc.) every byte of the
/// expansion maps back to the SOURCE byte offset of the originating
/// char. Downstream consumers that index `source_text` by cluster
/// (caret rendering, hit-testing, BiDi reordering, revision overlays)
/// therefore always land on a UTF-8 char boundary.
///
/// Tab substitution preserves byte alignment (`\t` and ` ` are both
/// 1-byte ASCII), so when caps is off the map is unnecessary.
///
/// Returns `(Cow::Borrowed(src), None)` for the no-op case to avoid
/// allocation on the 99% path.
pub(crate) fn transform_for_shape(
    src: &str,
    caps: bool,
    tabs_to_space: bool,
) -> (Cow<'_, str>, Option<Vec<u32>>) {
    if !caps && !tabs_to_space {
        return (Cow::Borrowed(src), None);
    }
    if !caps {
        return (Cow::Owned(src.replace('\t', " ")), None);
    }
    /* Caps path — must construct the transformed→source byte map. */
    let mut upper = String::with_capacity(src.len());
    let mut map: Vec<u32> = Vec::with_capacity(src.len());
    for (src_byte_idx, ch) in src.char_indices() {
        let normalized = if tabs_to_space && ch == '\t' { ' ' } else { ch };
        for upper_ch in normalized.to_uppercase() {
            let before = upper.len();
            upper.push(upper_ch);
            for _ in before..upper.len() {
                map.push(src_byte_idx as u32);
            }
        }
    }
    (Cow::Owned(upper), Some(map))
}

/// The style span covering byte `offset`. `cfg.spans` covers the whole
/// paragraph with no gaps, in order, so a miss only happens past the text end.
/// Every piece of every width probe asks: a search, not a walk (issue #1124).
pub(crate) fn style_at(spans: &[StyleSpan], offset: u32) -> Option<&StyleSpan> {
    let next = spans.partition_point(|s| s.end <= offset);
    spans.get(next).filter(|s| s.start <= offset)
}

/// Total advance of `text` shaped with per-script fonts and per-span sizes —
/// the greedy probe's width estimate. `abs_start` is `text`'s byte offset in
/// the paragraph. Shapes through [`shape_stretch`], exactly as
/// [`build_line`] does (issue #701: one buffer per stretch that shares face
/// and size, context across the rest), so a fitted candidate measures
/// consistently with the line eventually built. Asked through
/// [`crate::probe::Probe`], which knows the line around it (`lead`).
pub(crate) fn measure_text(
    fonts: &FontStack,
    text: &str,
    abs_start: u32,
    spans: &[StyleSpan],
    direction: ShapingDirection,
    inline_objects: &[InlineObjectInfo],
    lead: Option<(Script, bool)>,
) -> f32 {
    let mut total = 0.0_f32;
    let shaped = shape_stretch(
        fonts,
        text,
        abs_start,
        spans,
        inline_objects,
        direction,
        lead,
    );
    for unit in &shaped {
        total += match unit {
            ShapedPiece::Object { piece, resolved } => {
                object_advance(fonts, piece, resolved, direction)
            }
            ShapedPiece::Text { glyphs, range, .. } => glyphs
                .iter()
                .map(|g| painted_advance(inline_objects, range.start, g))
                .sum::<f32>(),
        };
    }
    total
}

/// One glyph of a measured text ([`measure_clusters`]).
pub(crate) struct MeasuredGlyph {
    /// The byte its cluster starts at.
    pub at: usize,
    pub advance: f32,
    /// See [`text_pipeline::ShapedGlyph::ends_clean`].
    pub ends_clean: bool,
    pub begins_clean: bool,
}

/// Issue #1160 — the text `part` of `cfg`'s paragraph shaped like
/// [`measure_text`] shapes it: glyph by glyph, in the order of the text, behind
/// what `out` holds.
pub(crate) fn measure_clusters(
    cfg: &ParagraphConfig<'_>,
    part: std::ops::Range<usize>,
    direction: ShapingDirection,
    lead: Option<(Script, bool)>,
    out: &mut Vec<MeasuredGlyph>,
) {
    let shaped = shape_stretch(
        cfg.fonts,
        &cfg.text[part.clone()],
        part.start as u32,
        cfg.spans,
        cfg.inline_objects,
        direction,
        lead,
    );
    for unit in &shaped {
        match unit {
            /* No letter joins to what stands for an object. */
            ShapedPiece::Object { piece, resolved } => out.push(MeasuredGlyph {
                at: piece.range.start as usize,
                advance: object_advance(cfg.fonts, piece, resolved, direction),
                ends_clean: true,
                begins_clean: true,
            }),
            ShapedPiece::Text { glyphs, range, .. } => {
                let from = out.len();
                out.extend(glyphs.iter().map(|g| MeasuredGlyph {
                    at: (range.start + g.cluster) as usize,
                    advance: painted_advance(cfg.inline_objects, range.start, g),
                    ends_clean: g.ends_clean,
                    begins_clean: g.begins_clean,
                }));
                /* Glyphs stand from left to right. */
                if matches!(direction, ShapingDirection::Rtl) {
                    out[from..].reverse();
                }
            }
        }
    }
}

/// Issue #767 — every glyph measures the advance [`build_line`] gives it: an
/// in-line picture its reserved width. `start` is the byte `glyph`'s cluster
/// counts from.
fn painted_advance(
    objects: &[InlineObjectInfo],
    start: u32,
    glyph: &text_pipeline::ShapedGlyph,
) -> f32 {
    text_glyph_advance(
        sentinel_object(objects, start + glyph.cluster),
        glyph.x_advance,
    )
}

/// What the piece `piece` measures that stands for an object or a symbol.
/// Issue #80 — a note marker measures what its piece will shape. Issue #357 — a
/// symbol measures its Unicode equivalent in the face it will draw in; a
/// positional tab measures nothing (its advance is resolved on the laid-out
/// line).
fn object_advance(
    fonts: &FontStack,
    piece: &Piece<'_>,
    resolved: &text_pipeline::Resolved<'_>,
    direction: ShapingDirection,
) -> f32 {
    let sf = piece.span.face_for(piece.complex);
    /* Issue #730 — a symbol code of an unloaded symbol font measures the
    character it stands for, in the face that draws it (`build_line`'s symbol
    piece). */
    if let Some(mapped) = piece.symbol {
        if drawn_box(resolved.face, mapped).is_some() {
            return character_box(mapped, sf.px_size).1.1;
        }
        let (_, sym_face, sym_text) =
            symbol_face(fonts, &mapped.to_string(), (resolved.id, resolved.face));
        return shape_text(sym_face, &sym_text, ShapingDirection::Ltr, sf.px_size).total_advance;
    }
    match piece.marker.map(|m| &m.kind) {
        Some(InlineObjectInfoKind::FormBox { size_px, .. }) => {
            form_box_measure(*size_px, sf.px_size).1
        }
        Some(InlineObjectInfoKind::FormText { text: shown }) => line_advance(&entry_runs(
            fonts,
            shown,
            &piece.span,
            direction,
            piece.range.clone(),
        )),
        Some(
            kind @ (InlineObjectInfoKind::NoteMarker { text: sym, .. }
            | InlineObjectInfoKind::Symbol { text: sym, .. }),
        ) => {
            let own = match kind {
                InlineObjectInfoKind::Symbol { font, .. } => {
                    let own = symbol_font(fonts, font, sf, *resolved);
                    let first = sym.chars().next();
                    if first.is_some_and(|c| drawn_box(own.face, c).is_some()) {
                        return character_box('\u{2610}', sf.px_size).1.1;
                    }
                    own
                }
                _ => *resolved,
            };
            let (_, sym_face, sym_text) = symbol_face(fonts, sym, (own.id, own.face));
            shape_mark(sym_face, &sym_text, &piece.span, sf.px_size).total_advance
        }
        Some(InlineObjectInfoKind::Math(math)) => math.width,
        _ => 0.0,
    }
}

/// Horizontal offset of a line within its paragraph's content width.
/// `Center` centres the line; `End` flushes it to the writing-direction
/// trailing edge; `Start` / `Justify` flush to the leading edge — which is the
/// right edge for an RTL base, so a short RTL line still hugs the margin.
///
/// Issue #702 — `hang` is the advance of the line's trailing white space
/// that hangs past the trailing margin ([`hanging_advance`]): only the INK
/// (`line_width - hang`) is aligned. After UAX #9 L1 that white space has
/// the paragraph level, so it is the visually rightmost part of an LTR line
/// and the LEFTMOST of an RTL one — whose origin therefore sits `hang` left
/// of its aligned ink. `hang == 0` is the pre-#702 offset, bit for bit.
fn alignment_origin_x(
    line_width: f32,
    hang: f32,
    content_width: f32,
    alignment: Alignment,
    base: ShapingDirection,
) -> f32 {
    let rtl = matches!(base, ShapingDirection::Rtl);
    let ink = line_width - hang;
    match alignment {
        Alignment::Center => {
            let ink_left = (content_width - ink) / 2.0;
            if rtl { ink_left - hang } else { ink_left }
        }
        /* `End` — the trailing edge: visual-right for an LTR base, visual-left
        (offset 0) for RTL. */
        Alignment::End => {
            if rtl {
                0.0 - hang
            } else {
                content_width - ink
            }
        }
        /* `Start` leads; `Justify` already stretched the line to the full
        width, so its leftover offset follows the same leading-edge rule. An
        RTL line's leading (right) edge is its ink's, whatever hangs on the
        left. */
        Alignment::Start | Alignment::Justify => {
            if rtl && ink < content_width - 0.5 {
                content_width - line_width
            } else if rtl {
                0.0 - hang
            } else {
                0.0
            }
        }
    }
}

/// Issue #882 — where the text of a line that leads in by `lead` starts: the
/// line is aligned lead and text together, the lead on the leading side.
fn text_origin_x(
    line: &LineBox,
    lead: f32,
    hang: f32,
    content_width: f32,
    base: ShapingDirection,
) -> f32 {
    let width = line.width + lead;
    let origin = alignment_origin_x(width, hang, content_width, line.alignment, base);
    match base {
        ShapingDirection::Ltr => origin + lead,
        ShapingDirection::Rtl => origin,
    }
}

/// A glyph located within a line's run tree, tagged with the source character
/// it maps to — the working unit for justification.
struct JustifySlot {
    run: usize,
    glyph: usize,
    ch: char,
    arabic: bool,
}

/// Flatten a line's glyphs into [`JustifySlot`]s in visual order, resolving the
/// source character of each via its run's `source_range` + `cluster`.
fn line_glyph_slots(line: &LineBox, source_text: &str) -> Vec<JustifySlot> {
    let mut slots: Vec<JustifySlot> = Vec::new();
    for (ri, run) in line.runs.iter().enumerate() {
        for (gi, g) in run.glyphs.iter().enumerate() {
            let offset = (run.source_range.start + g.cluster) as usize;
            let ch = source_text[offset..].chars().next().unwrap_or(' ');
            slots.push(JustifySlot {
                run: ri,
                glyph: gi,
                ch,
                arabic: is_arabic_codepoint(ch),
            });
        }
    }
    slots
}

/// Justify a line of the middle of the paragraph by how it ended: it wrapped
/// (`broke`), or — issue #603 — a soft break ends it, which stretches it like
/// Word unless the document says otherwise ([`BreakRules`]). A soft break may
/// leave most of the line empty, so only its spaces take the room: a Kashida
/// that long is no letter any more, and a line of one word stays as it is.
/// Text a center / right / decimal tab placed did not wrap here, so it stays
/// at its stop (issue #808). `true`: see [`justify_line`].
fn justify_ended_line(
    line: &mut LineBox,
    broke: bool,
    width: f32,
    cfg: &ParagraphConfig<'_>,
    last_tab: Option<PlacedTab>,
) -> bool {
    let stretches = broke
        || (cfg.breaks.stretches(line, cfg.text) && !last_tab.is_some_and(|t| t.is_aligned()));
    stretches && justify_line(line, width, cfg.text, cfg.fonts, broke, last_tab)
}

/// Issue #1241 — `line` took one word more than fits `width`: the spaces
/// justification moves become narrower until the line's ink ends there.
fn squeeze_line(
    line: &mut LineBox,
    width: f32,
    cfg: &ParagraphConfig<'_>,
    last_tab: Option<PlacedTab>,
) {
    let (slots, hang) = justify_slots(line, cfg.text, last_tab);
    let over = (line.width - hang) - width;
    if over > 0.0 {
        distribute_to_spaces(line, &slots, -over, cfg.fonts);
        line.width = line_advance(&line.runs);
    }
}

/// The glyphs of `line` justification may move: those behind its last tab and
/// in front of the white space it ends with, which hangs past the margin
/// (issue #702) and whose advance comes second.
fn justify_slots(
    line: &LineBox,
    source_text: &str,
    last_tab: Option<PlacedTab>,
) -> (Vec<JustifySlot>, f32) {
    let (ink_end, hang) = trailing_white_space(line, source_text);
    let from = last_tab.map_or(0, |tab| tab.end);
    let mut slots = line_glyph_slots(line, source_text);
    slots.retain(|s| {
        let run = &line.runs[s.run];
        (from..ink_end).contains(&((run.source_range.start + run.glyphs[s.glyph].cluster) as usize))
    });
    (slots, hang)
}

/// Pick a justify strategy for the line — Kashida for Arabic, spaces for Latin,
/// a weighted split for mixed — and stretch the line to `target_width`. Without
/// `kashida` only spaces stretch.
///
/// Issue #808 — only the text behind the line's last tab stretches, as in
/// Word: what stands in front of a tab keeps its place, and a tab is never
/// a gap to widen. An ALIGNED last tab whose text wrapped gives its room
/// back to that text's spaces.
///
/// `true`: the line asks for more strokes than [`MAX_LINE_STROKES`], and some
/// of the room stays white ([`DegradeReason::KashidaCapped`]).
fn justify_line(
    line: &mut LineBox,
    target_width: f32,
    source_text: &str,
    fonts: &FontStack,
    kashida: bool,
    last_tab: Option<PlacedTab>,
) -> bool {
    let (slots, hang) = justify_slots(line, source_text, last_tab);
    let from = last_tab.map_or(0, |tab| tab.end);
    if let Some(tab) = last_tab
        && tab.is_aligned()
        && slots.iter().any(|s| is_justify_space(s.ch))
    {
        crate::tabs::collapse(line, &tab);
    }
    let extra = target_width - (line.width - hang);
    if extra <= 0.0 || slots.is_empty() {
        return false;
    }

    let arabic_count = slots.iter().filter(|s| s.arabic).count();
    let mode = if arabic_count == 0 || !kashida {
        JustifyMode::Space
    } else if arabic_count == slots.len() {
        JustifyMode::Kashida
    } else {
        JustifyMode::Mixed
    };

    let mut capped = false;
    match mode {
        JustifyMode::None => {}
        JustifyMode::Space => distribute_to_spaces(line, &slots, extra, fonts),
        JustifyMode::Kashida => {
            capped = distribute_to_kashida_points(line, source_text, from, extra, fonts);
        }
        JustifyMode::Mixed => {
            let space_count = slots.iter().filter(|s| is_justify_space(s.ch)).count();
            let arabic_share = if space_count == 0 {
                extra
            } else {
                extra * (arabic_count as f32) / (arabic_count + space_count * 2) as f32
            };
            /* Spaces first: `distribute_to_kashida_points` inserts Tatweel
            glyphs, which would shift the space slots' glyph indices. */
            distribute_to_spaces(line, &slots, extra - arabic_share, fonts);
            capped = distribute_to_kashida_points(line, source_text, from, arabic_share, fonts);
        }
    }

    line.width = line_advance(&line.runs);
    capped
}

/// Issue #1159 — the most Kashida strokes (Tatweel glyphs) one line may hold:
/// as many as fill an A4 page on its side from margin to margin in 8 pt
/// letters. At a character scale of 1 % a line asks for a hundred thousand of
/// them, each a glyph to keep and to paint, and nobody sees one.
const MAX_LINE_STROKES: usize = 500;

/// Give the line's inter-word spaces, the U+0020s ([`is_justify_space`], issue
/// #603), the room `extra`, less than nothing when they are squeezed: each its
/// share by how wide a space of its text is ([`SpaceShares`], issue #1363). A
/// line without one keeps its width.
fn distribute_to_spaces(line: &mut LineBox, slots: &[JustifySlot], extra: f32, fonts: &FontStack) {
    let spaces: Vec<&JustifySlot> = slots.iter().filter(|s| is_justify_space(s.ch)).collect();
    let mut widths: Vec<f32> = Vec::with_capacity(spaces.len());
    for (i, s) in spaces.iter().enumerate() {
        widths.push(match i.checked_sub(1) {
            Some(last) if spaces[last].run == s.run => widths[last],
            _ => space_width(&line.runs[s.run], fonts),
        });
    }
    let Some(shares) = SpaceShares::of(&widths, extra) else {
        return;
    };
    for (s, width) in spaces.into_iter().zip(widths) {
        line.runs[s.run].glyphs[s.glyph].x_advance += shares.at(width);
    }
}

/// How wide a space of `run` is by itself. The one on the line may be kerned
/// with the letter behind it, which says nothing about its share of the room.
fn space_width(run: &VisualRun, fonts: &FontStack) -> f32 {
    let face = fonts.face(&run.font);
    let space = face.and_then(|face| face.glyph_metrics(' ', run.attrs.px_size).ok());
    let fx = &run.attrs.fx;
    space.map_or(0.0, |space| {
        (space.advance_width * fx.x_scale + fx.spacing_px).max(0.0)
    })
}

/// Issue #700 — one shaped cluster of a line, the unit Kashida scoring
/// works on: the glyphs of a run that share a `cluster` value (a base and
/// its marks, a ligature's one glyph, Amiri's two lam-alef glyphs are two
/// clusters), with the source characters they were shaped from.
struct LineCluster {
    run: usize,
    /// The cluster's glyphs in its run, visual order.
    glyphs: std::ops::Range<usize>,
    /// Paragraph-absolute source bytes.
    src: std::ops::Range<usize>,
    join: ClusterJoin,
}

/// How a cluster takes part in cursive joining, read off ALL its
/// characters (never only the first one).
#[derive(Clone, Copy)]
enum ClusterJoin {
    /// Only combining marks (a haraka in a cluster of its own): invisible
    /// to joining, it rides with the letter before it.
    Transparent,
    /// Space, punctuation, an object, a synthetic glyph: ends the word.
    Break,
    /// A letter cluster: its logical-start side joins through `first`
    /// (its first non-mark character), its logical-end side through
    /// `last` (its last one) — a lam-alef ligature receives a stroke as a
    /// lam and gives none, because it ends in an alef.
    Letter { first: char, last: char },
}

/// Every cluster of `line`, visual order (runs left to right, each run's
/// glyphs left to right).
fn line_clusters(line: &LineBox, source_text: &str) -> Vec<LineCluster> {
    let mut out = Vec::new();
    for (ri, run) in line.runs.iter().enumerate() {
        let base = run.source_range.start as usize;
        let end = (run.source_range.end as usize).min(source_text.len());
        /* The run's distinct clusters, ascending — they partition its
        source bytes (exactly `format-pdf`'s `/ToUnicode` reading). */
        let mut starts: Vec<usize> = run
            .glyphs
            .iter()
            .filter(|g| !g.synthetic)
            .map(|g| base + g.cluster as usize)
            .collect();
        starts.sort_unstable();
        starts.dedup();
        let mut gi = 0;
        while gi < run.glyphs.len() {
            let g = &run.glyphs[gi];
            if g.synthetic {
                out.push(LineCluster {
                    run: ri,
                    glyphs: gi..gi + 1,
                    src: 0..0,
                    join: ClusterJoin::Break,
                });
                gi += 1;
                continue;
            }
            let mut gj = gi + 1;
            while gj < run.glyphs.len()
                && !run.glyphs[gj].synthetic
                && run.glyphs[gj].cluster == g.cluster
            {
                gj += 1;
            }
            let start = base + g.cluster as usize;
            let stop = starts
                .get(starts.partition_point(|&c| c <= start))
                .copied()
                .unwrap_or(end)
                .min(end);
            let chars = source_text.get(start..stop).unwrap_or("");
            let mut letters = chars
                .chars()
                .filter(|&c| join_role(c) != JoinRole::Transparent);
            let join = match (letters.next(), letters.next_back()) {
                (None, _) if chars.is_empty() => ClusterJoin::Break,
                (None, _) => ClusterJoin::Transparent,
                (Some(first), last) => {
                    let last = last.unwrap_or(first);
                    if join_role(first) == JoinRole::NonJoining
                        && join_role(last) == JoinRole::NonJoining
                    {
                        ClusterJoin::Break
                    } else {
                        ClusterJoin::Letter { first, last }
                    }
                }
            };
            out.push(LineCluster {
                run: ri,
                glyphs: gi..gj,
                src: start..stop,
                join,
            });
            gi = gj;
        }
    }
    out
}

/// `true` when the clusters `seq` (any order) cover one contiguous byte
/// range — nothing of the text between them is missing from the line here.
fn logically_contiguous(seq: &[&LineCluster]) -> bool {
    let mut ranges: Vec<std::ops::Range<usize>> = seq.iter().map(|c| c.src.clone()).collect();
    ranges.sort_unstable_by_key(|r| r.start);
    ranges.windows(2).all(|w| w[0].end == w[1].start)
}

/// Distribute `extra` width across Kashida elongation points.
///
/// Candidates are cursive JUNCTIONS between two letter clusters
/// (issue #700), scored by Unicode `Joining_Type` (PHASE_3_RENDER_RTL.md
/// §6): the logically-earlier cluster's LAST letter must carry a
/// left-joining form and the later cluster's FIRST letter a right-joining
/// form. A Tatweel never lands inside a cluster (a ligature, a base and
/// its marks) and never between a lam and its alef; mark-only clusters
/// ride with the letter before them. Each candidate is scored into a
/// Microsoft priority band, and one kashida per word — at the word's
/// highest-priority stroke — receives an equal share of `extra`. Only the
/// text from byte `from` on takes part (#808: what is behind the line's
/// last tab). `true`: some of them past [`MAX_LINE_STROKES`] stay white.
fn distribute_to_kashida_points(
    line: &mut LineBox,
    source_text: &str,
    from: usize,
    extra: f32,
    fonts: &FontStack,
) -> bool {
    let clusters = line_clusters(line, source_text);
    /* Walk the clusters in visual order, grouping logically adjacent
    letter clusters into words: a break cluster (or a gap in the text)
    ends a word, mark-only clusters are transparent. Each pair of letter
    clusters next to each other — only marks between them — is a junction
    candidate; its Tatweel gap is on the LATER letter's side facing the
    earlier one, so the marks between stay with the earlier letter. */
    let mut words: Vec<Vec<((usize, usize), KashidaPriority)>> = Vec::new();
    let mut word: Vec<((usize, usize), KashidaPriority)> = Vec::new();
    let mut prev_letter: Option<usize> = None;
    let mut since_prev: Vec<usize> = Vec::new();
    for (ci, c) in clusters.iter().enumerate() {
        let join = if c.src.start < from {
            ClusterJoin::Break
        } else {
            c.join
        };
        match join {
            ClusterJoin::Transparent => since_prev.push(ci),
            ClusterJoin::Break => {
                if !word.is_empty() {
                    words.push(take(&mut word));
                }
                prev_letter = None;
                since_prev.clear();
            }
            ClusterJoin::Letter { .. } => {
                if let Some(pi) = prev_letter {
                    let mut seq: Vec<&LineCluster> = vec![&clusters[pi], c];
                    seq.extend(since_prev.iter().map(|&k| &clusters[k]));
                    if logically_contiguous(&seq) {
                        let (left, right) = (&clusters[pi], c);
                        /* The logically earlier of the two reads first. */
                        let (earlier, later, gap) = if right.src.start < left.src.start {
                            /* Right-to-left: the gap follows the later
                            (left) cluster's last glyph. */
                            (right, left, (left.run, left.glyphs.end))
                        } else {
                            /* Left-to-right: the gap precedes the later
                            (right) cluster's first glyph. */
                            (left, right, (right.run, right.glyphs.start))
                        };
                        if let (
                            ClusterJoin::Letter { last: after, .. },
                            ClusterJoin::Letter { first: next, .. },
                        ) = (earlier.join, later.join)
                            && let Some(priority) = kashida_point(after, next)
                        {
                            word.push((gap, priority));
                        }
                    } else if !word.is_empty() {
                        words.push(take(&mut word));
                    }
                }
                prev_letter = Some(ci);
                since_prev.clear();
            }
        }
    }
    if !word.is_empty() {
        words.push(word);
    }

    /* One kashida per word, at its highest-priority stroke (the first —
    leftmost — on a tie); `extra` splits evenly across those points. */
    let mut sites: Vec<(usize, usize)> = words
        .iter()
        .filter_map(|w| w.iter().min_by_key(|&&(_, p)| p).map(|&(gap, _)| gap))
        .collect();
    if sites.is_empty() {
        return false;
    }
    let per = extra / sites.len() as f32;
    sites.sort_unstable();
    sites.dedup();
    let mut room = MAX_LINE_STROKES;
    let mut capped = false;
    for of_run in sites.chunk_by(|a, b| a.0 == b.0) {
        let gaps = of_run.iter().map(|&(_, gap)| gap);
        capped |= inject_kashida(&mut line.runs[of_run[0].0], gaps, per, &mut room, fonts);
    }
    capped
}

/// Fill a Kashida elongation of width `extra` at each of the glyph `gaps` of
/// `run` (`gap`: between `glyphs[gap - 1]` and `glyphs[gap]`; ascending) with
/// real Tatweel (U+0640) ink instead of white space (Backlog #2).
///
/// Tiles `n` natural-width Tatweel glyphs — the count nearest `extra /
/// tatweel advance` — and parks the sub-Tatweel remainder on the glyph
/// before the gap (the first Tatweel at a run's start) so the total
/// elongation width stays exact. Every synthetic glyph copies the cluster
/// of the glyph it stretches (the one before the gap, else the one after
/// it), so it maps to the same source byte and the byte<->glyph map used
/// by hit-testing is preserved. Falls back to a plain advance bump when
/// the font carries no Tatweel glyph, and when the line has no `room` for
/// that many (`true`: that happened).
fn inject_kashida(
    run: &mut VisualRun,
    gaps: impl Iterator<Item = usize>,
    extra: f32,
    room: &mut usize,
    fonts: &FontStack,
) -> bool {
    if run.glyphs.is_empty() {
        return false;
    }
    let tatweel = fonts.face(&run.font).and_then(|face| {
        let gid = face.glyph_id('\u{0640}')?;
        let adv = face
            .glyph_metrics('\u{0640}', run.attrs.px_size)
            .ok()?
            .advance_width
            * run.attrs.fx.x_scale;
        (adv > 0.0).then_some((gid, adv))
    });
    let mut capped = false;
    /* In one pass: a gap at a time, each one moves the rest of the run. */
    let mut letters = take(&mut run.glyphs).into_iter();
    let mut read = 0;
    for gap in gaps {
        run.glyphs.extend(letters.by_ref().take(gap - read));
        read = gap;
        let strokes = tatweel.map(|(gid, adv)| {
            let n = ((extra / adv).round() as i64).max(1) as usize;
            (gid, adv, n)
        });
        let fits = strokes.filter(|&(_, _, n)| n <= *room);
        capped |= strokes.is_some() && fits.is_none();
        let stretched = run.glyphs.len().checked_sub(1);
        let Some((id, adv, n)) = fits else {
            /* The white gap of Phase 3. */
            match stretched {
                Some(i) => run.glyphs[i].x_advance += extra,
                None => {
                    let first = letters.next();
                    read += usize::from(first.is_some());
                    run.glyphs.extend(first.map(|g| PositionedGlyph {
                        x_advance: g.x_advance + extra,
                        ..g
                    }));
                }
            }
            continue;
        };
        *room -= n;
        let cluster = match stretched {
            Some(i) => run.glyphs[i].cluster,
            None => letters.as_slice().first().map_or(0, |g| g.cluster),
        };
        let first = run.glyphs.len();
        let stroke = PositionedGlyph {
            id,
            cluster,
            x_advance: adv,
            synthetic: true,
            ..PositionedGlyph::placeholder()
        };
        run.glyphs.extend(std::iter::repeat_n(stroke, n));
        run.glyphs[stretched.unwrap_or(first)].x_advance += extra - (n as f32) * adv;
    }
    run.glyphs.extend(letters);
    capped
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINE_SEP: &str = "\u{2028}";

    #[test]
    fn soft_break_segments_no_separator_is_single_full_range() {
        /* The fast path: text without a soft break yields exactly one
        range spanning the whole string, so `compose_lines` delegates
        straight to the width-breaker — byte-identical to the old path. */
        assert_eq!(soft_break_segments("hello world"), vec![(0, 11)]);
        assert_eq!(soft_break_segments(""), vec![(0, 0)]);
    }

    #[test]
    fn soft_break_segments_form_feed_ends_its_line() {
        /* Issue #75 — "ab\u{C}cd": the FORM FEED (1 byte at 2) stays on
        the first range; the second starts behind it. */
        assert_eq!(soft_break_segments("ab\u{C}cd"), vec![(0, 3), (3, 5)]);
        /* Trailing: no empty range — byte-identical to the pre-#75 shape. */
        assert_eq!(soft_break_segments("ab\u{C}"), vec![(0, 3)]);
        /* Mixed with a soft break. */
        let s = "a\u{C}b\u{2028}c";
        assert_eq!(soft_break_segments(s), vec![(0, 2), (2, 3), (6, 7)]);
    }

    #[test]
    fn soft_break_segments_splits_and_excludes_separator() {
        /* "a\u{2028}b": separator is 3 bytes at offset 1. Rendered ranges
        are [0,1) = "a" and [4,5) = "b" — the separator bytes [1,4) are
        excluded from BOTH, so it never shapes to a glyph. */
        let s = format!("a{LINE_SEP}b");
        assert_eq!(soft_break_segments(&s), vec![(0, 1), (4, 5)]);
    }

    #[test]
    fn soft_break_segments_trailing_separator_adds_empty_range() {
        /* "a\u{2028}" → "a" then an EMPTY range so a blank line exists for
        the caret to rest on after the break. */
        let s = format!("a{LINE_SEP}");
        assert_eq!(soft_break_segments(&s), vec![(0, 1), (4, 4)]);
    }

    #[test]
    fn soft_break_segments_leading_and_doubled_separators_are_empty_ranges() {
        /* Leading break → empty first range. */
        let lead = format!("{LINE_SEP}b");
        assert_eq!(soft_break_segments(&lead), vec![(0, 0), (3, 4)]);
        /* Doubled break → empty middle range (a blank line between). */
        let doubled = format!("a{LINE_SEP}{LINE_SEP}b");
        assert_eq!(soft_break_segments(&doubled), vec![(0, 1), (4, 4), (7, 8)]);
    }

    #[test]
    fn first_line_offset_applies_to_absolute_first_line_only() {
        /* THE GOLDEN RULE. Line 0 gets the full first-line indent (minus
        any hanging); every later line — soft-wrapped OR forced by a soft
        break — gets exactly zero, so it hugs `indent_start`. */
        assert_eq!(first_line_offset_px(0, 20.0, 0.0), 20.0);
        assert_eq!(first_line_offset_px(1, 20.0, 0.0), 0.0);
        assert_eq!(first_line_offset_px(2, 20.0, 0.0), 0.0);
        /* Hanging indent: line 0 pulls BACK by the hanging amount; later
        lines still get zero offset (they sit at `indent_start`). */
        assert_eq!(first_line_offset_px(0, 0.0, 18.0), -18.0);
        assert_eq!(first_line_offset_px(1, 0.0, 18.0), 0.0);
    }

    #[test]
    fn transform_for_shape_noop_borrows() {
        let (text, map) = transform_for_shape("hello", false, false);
        assert!(matches!(text, Cow::Borrowed(_)));
        assert_eq!(text.as_ref(), "hello");
        assert!(map.is_none());
    }

    #[test]
    fn transform_for_shape_tabs_only_skips_map() {
        let (text, map) = transform_for_shape("a\tb", false, true);
        assert_eq!(text.as_ref(), "a b");
        assert!(
            map.is_none(),
            "tab subs are byte-aligned, no cluster remap needed"
        );
    }

    #[test]
    fn transform_for_shape_maps_german_sharp_s() {
        /* `Straße` = S t r a ß e at byte indices 0,1,2,3,4,6
        (ß is 2 UTF-8 bytes at byte index 4). Uppercase expands
        ß → "SS" so the transformed text is 7 ASCII bytes "STRASSE";
        the two "SS" bytes both map back to source byte index 4. */
        let (text, map) = transform_for_shape("Straße", true, false);
        assert_eq!(text.as_ref(), "STRASSE");
        let map = map.expect("caps path returns map");
        assert_eq!(map, vec![0, 1, 2, 3, 4, 4, 6]);
    }

    #[test]
    fn transform_for_shape_maps_ligature_expansion() {
        /* `ﬁle`: ﬁ (U+FB01) is 3 UTF-8 bytes at index 0, then `l`
        at index 3, `e` at index 4. ﬁ uppercases to "FI" (2 ASCII
        bytes), so the transformed string is 4 bytes "FILE" and the
        first two bytes both map back to source byte 0. */
        let (text, map) = transform_for_shape("ﬁle", true, false);
        assert_eq!(text.as_ref(), "FILE");
        let map = map.expect("caps path returns map");
        assert_eq!(map, vec![0, 0, 3, 4]);
    }

    #[test]
    fn transform_for_shape_greek_final_sigma() {
        /* `ως` (omega + final sigma): ω at byte 0 (2 bytes),
        ς at byte 2 (2 bytes). Uppercase → ΩΣ, same byte width.
        Map is identity in source-space. */
        let (text, map) = transform_for_shape("ως", true, false);
        assert_eq!(text.as_ref(), "ΩΣ");
        let map = map.expect("caps path returns map");
        assert_eq!(map, vec![0, 0, 2, 2]);
    }

    #[test]
    fn transform_for_shape_caps_with_tabs() {
        /* `a\tß` — tab at byte 1, ß at byte 2 (2 bytes). With caps
        + tab subs: tab → ' ', ß → "SS". Transformed = "A SS",
        map = [0,1,2,2]. */
        let (text, map) = transform_for_shape("a\tß", true, true);
        assert_eq!(text.as_ref(), "A SS");
        let map = map.expect("caps path returns map");
        assert_eq!(map, vec![0, 1, 2, 2]);
    }

    /* ---------- L2.1 (#6) tab stops ---------- */

    use crate::boxes::TabLeaderKind;
    use crate::tabs::apply_tabs_unbounded;

    fn test_glyph(cluster: u32, x_advance: f32) -> PositionedGlyph {
        PositionedGlyph {
            id: 0,
            cluster,
            x_advance,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_picture: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            float: None,
            leader: None,
        }
    }

    fn test_attrs() -> TextAttrs {
        TextAttrs {
            px_size: 12.0,
            color: [0, 0, 0, 255],
            faux_bold: false,
            faux_italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            baseline_shift_px: 0.0,
            fx: Default::default(),
        }
    }

    /// Build a one-run LineBox where each `(cluster_byte, x_advance)`
    /// pair describes one glyph in visual order. `source_range` spans
    /// the entire input text so the cluster lookup in
    /// `apply_tabs_unbounded` resolves against `text`.
    fn line_with_glyphs(text: &str, glyphs: &[(u32, f32)]) -> LineBox {
        let runs = vec![VisualRun {
            glyphs: glyphs
                .iter()
                .copied()
                .map(|(c, a)| test_glyph(c, a))
                .collect(),
            font: "test".to_string(),
            direction: ShapingDirection::Ltr,
            source_range: 0..text.len() as u32,
            attrs: test_attrs(),
            metrics_font: None,
            reads_as: None,
            math: None,
        }];
        LineBox {
            origin: Point::default(),
            baseline: 0.0,
            height: 0.0,
            spare: 0.0,
            width: 0.0,
            runs: runs.into(),
            alignment: Alignment::Start,
            source_start: 0,
            segments: Vec::new(),
            segment: 0,
            hyphen: crate::boxes::LineHyphen::None,
        }
    }

    fn assert_close(actual: f32, expected: f32, label: &str) {
        let delta = (actual - expected).abs();
        assert!(
            delta < 0.001,
            "{label}: expected {expected}, got {actual} (Δ {delta})"
        );
    }

    #[test]
    fn tab_pen_starts_at_indent_for_indented_ltr() {
        /* Pen starts at `leading_off_px = 20`. Tab at line-local 0
        becomes paragraph-relative 20; next stop after 20 is 100;
        tab.x_advance = 80 so the next glyph lands at paragraph
        position 100. */
        let mut line = line_with_glyphs("\tA", &[(0, 0.0), (1, 10.0)]);
        let stops = [(100.0_f32, TabKind::Left, None)];
        apply_tabs_unbounded(&mut line, "\tA", &stops, 20.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[0].x_advance;
        assert_close(tab_adv, 80.0, "tab fills from 20 to 100");
        /* Line.width = paragraph-relative pen (110) - leading_off (20) = 90. */
        assert_close(line.width, 90.0, "line width is line-local extent");
    }

    #[test]
    fn tab_kind_center_lands_segment_midpoint_at_stop() {
        /* text = "X\tWORD"; X has advance 10. Tab kind = Center.
        Stop = 100. Segment "WORD" advance = 40 (4 glyphs × 10).
        Expected: tab.x_advance = 100 - 10 - 40/2 = 70.
        Segment midpoint then lands at pen=80 + 20 = 100. */
        let mut line = line_with_glyphs(
            "X\tWORD",
            &[
                (0, 10.0),
                (1, 0.0),
                (2, 10.0),
                (3, 10.0),
                (4, 10.0),
                (5, 10.0),
            ],
        );
        let stops = [(100.0_f32, TabKind::Center, None)];
        apply_tabs_unbounded(&mut line, "X\tWORD", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(tab_adv, 70.0, "Center: tab fills to stop - w/2");
        /* Recompute pen at midpoint of segment for sanity. */
        let pen_after_tab = 10.0 + tab_adv;
        let segment_midpoint = pen_after_tab + 40.0 / 2.0;
        assert_close(segment_midpoint, 100.0, "segment midpoint at stop");
    }

    #[test]
    fn tab_kind_right_lands_segment_right_at_stop() {
        /* Same shape as the Center test but kind = Right. tab.x_advance
        = 100 - 10 - 40 = 50. Segment right edge at 60 + 40 = 100. */
        let mut line = line_with_glyphs(
            "X\tWORD",
            &[
                (0, 10.0),
                (1, 0.0),
                (2, 10.0),
                (3, 10.0),
                (4, 10.0),
                (5, 10.0),
            ],
        );
        let stops = [(100.0_f32, TabKind::Right, None)];
        apply_tabs_unbounded(&mut line, "X\tWORD", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(tab_adv, 50.0, "Right: tab fills to stop - w");
        let pen_after_tab = 10.0 + tab_adv;
        let segment_right = pen_after_tab + 40.0;
        assert_close(segment_right, 100.0, "segment right edge at stop");
    }

    #[test]
    fn leadered_right_tab_marks_the_tab_glyph_and_keeps_geometry() {
        /* Issue #81 — a TOC entry "X\t12": right tab at 100 with a dot
        leader. The advance is exactly the plain Right-tab advance (the
        leader is paint-only); the tab glyph carries the leader kind. */
        let glyphs = [(0, 10.0), (1, 0.0), (2, 10.0), (3, 10.0)];
        let mut plain = line_with_glyphs("X\t12", &glyphs);
        let mut dotted = line_with_glyphs("X\t12", &glyphs);
        apply_tabs_unbounded(
            &mut plain,
            "X\t12",
            &[(100.0_f32, TabKind::Right, None)],
            0.0,
            ShapingDirection::Ltr,
        );
        apply_tabs_unbounded(
            &mut dotted,
            "X\t12",
            &[(100.0_f32, TabKind::Right, Some(TabLeaderKind::Dot))],
            0.0,
            ShapingDirection::Ltr,
        );
        assert_close(dotted.runs[0].glyphs[1].x_advance, 70.0, "right tab fill");
        assert_close(
            dotted.runs[0].glyphs[1].x_advance,
            plain.runs[0].glyphs[1].x_advance,
            "leader is geometry-neutral",
        );
        assert_eq!(dotted.runs[0].glyphs[1].leader, Some(TabLeaderKind::Dot));
        assert_eq!(plain.runs[0].glyphs[1].leader, None);
        assert_eq!(dotted.runs[0].glyphs[0].leader, None, "only the tab glyph");
    }

    #[test]
    fn tab_kind_decimal_lands_separator_at_stop_dot() {
        /* text = "X\t12.5"; "1" + "2" advance to the '.' at cluster 4.
        decimal_offset = 20 (two digits × 10 each). tab.x_advance =
        100 - 10 - 20 = 70. Decimal sits at pen 80 + 20 = 100. */
        let mut line = line_with_glyphs(
            "X\t12.5",
            &[
                (0, 10.0),
                (1, 0.0),
                (2, 10.0),
                (3, 10.0),
                (4, 10.0),
                (5, 10.0),
            ],
        );
        let stops = [(100.0_f32, TabKind::DECIMAL_POINT, None)];
        apply_tabs_unbounded(&mut line, "X\t12.5", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(tab_adv, 70.0, "Decimal: tab fills to stop - decimal_offset");
        let pen_after_tab = 10.0 + tab_adv;
        let decimal_pos = pen_after_tab + 20.0;
        assert_close(decimal_pos, 100.0, "decimal separator at stop");
    }

    #[test]
    fn tab_kind_decimal_falls_back_to_right_when_no_separator() {
        /* text = "X\thello"; no number, so Decimal falls back to
        Right. tab.x_advance = 100 - 10 - 50 = 40. */
        let mut line = line_with_glyphs(
            "X\thello",
            &[
                (0, 10.0),
                (1, 0.0),
                (2, 10.0),
                (3, 10.0),
                (4, 10.0),
                (5, 10.0),
                (6, 10.0),
            ],
        );
        let stops = [(100.0_f32, TabKind::DECIMAL_POINT, None)];
        apply_tabs_unbounded(&mut line, "X\thello", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(
            tab_adv,
            40.0,
            "Decimal without separator falls back to Right",
        );
    }

    #[test]
    fn tab_clamp_when_segment_overflows_stop() {
        /* text = "X\tWORD"; stop = 15 (too close to fit). Center math
        gives 15 - 10 - 20 = -15: the tab gives way to its text and the
        text follows "X" directly, as in Word (issue #808 — it used to keep
        4 px, which pushed a right-aligned number past the margin). */
        let mut line = line_with_glyphs(
            "X\tWORD",
            &[
                (0, 10.0),
                (1, 0.0),
                (2, 10.0),
                (3, 10.0),
                (4, 10.0),
                (5, 10.0),
            ],
        );
        let stops = [(15.0_f32, TabKind::Center, None)];
        apply_tabs_unbounded(&mut line, "X\tWORD", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(tab_adv, 0.0, "an aligned tab gives way to its text");
    }

    #[test]
    fn tab_left_resolves_in_logical_order_for_rtl_visual_runs() {
        /* RTL line "A\tB": logical order is A(0), tab(1), B(2). After the
        per-line BiDi reorder the glyphs are STORED in visual order
        [B, tab, A] (clusters 2, 1, 0). The tab's fill must be computed
        from the content LOGICALLY before it (A, width 10), NOT the content
        visually before it (B, width 40). Pre-fix the visual-order pen used
        B's width and the Left advance ballooned — the RTL tab explosion. */
        let mut line = line_with_glyphs("A\tB", &[(2, 40.0), (1, 0.0), (0, 10.0)]);
        let stops = [(100.0_f32, TabKind::Left, None)];
        apply_tabs_unbounded(&mut line, "A\tB", &stops, 0.0, ShapingDirection::Rtl);

        /* Tab glyph is at visual index 1. Logical pen at the tab = width of
        A (10), so fill = 100 - 10 = 90 — NOT 100 - 40 = 60 (the old bug). */
        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(
            tab_adv,
            90.0,
            "RTL tab fills from the logical pen (A), not visual (B)",
        );
        /* line.width is the sum of advances (order-independent): 40+90+10. */
        assert_close(line.width, 140.0, "line width is the post-fill extent");
    }

    #[test]
    fn tab_right_measures_logical_following_segment_for_rtl() {
        /* RTL line "A\tBC": logical A(0), tab(1), B(2), C(3); stored in
        visual order [C, B, tab, A] (clusters 3, 2, 1, 0). A Right tab must
        measure the LOGICALLY-following segment "BC" (20+20=40), not the
        visually-following glyph A. fill = stop(100) - pen(10) - 40 = 50. */
        let mut line = line_with_glyphs("A\tBC", &[(3, 20.0), (2, 20.0), (1, 0.0), (0, 10.0)]);
        let stops = [(100.0_f32, TabKind::Right, None)];
        apply_tabs_unbounded(&mut line, "A\tBC", &stops, 0.0, ShapingDirection::Rtl);

        /* Tab glyph is at visual index 2. */
        let tab_adv = line.runs[0].glyphs[2].x_advance;
        assert_close(
            tab_adv,
            50.0,
            "Right tab measures the logical-following segment BC",
        );
    }

    /* Physical-left box-x of the glyph at visual index `idx` under RTL Start
    alignment: the line right-flushes, so line-local 0 sits at
    `content_width − line.width`. Single-run test lines only. */
    fn rtl_start_glyph_left(line: &LineBox, idx: usize, content_width: f32) -> f32 {
        let line_width: f32 = line.runs[0].glyphs.iter().map(|g| g.x_advance).sum();
        let before: f32 = line.runs[0].glyphs[..idx].iter().map(|g| g.x_advance).sum();
        (content_width - line_width) + before
    }

    #[test]
    fn tab_decimal_mirrors_interior_anchor_for_rtl_embedded_ltr_number() {
        /* Issue #20 — RTL Arabic "س" + tab + embedded LTR number "3.5",
        Decimal tab @ 100 in a 200-wide content box. Post-BiDi visual order
        is [3, ., 5, tab, س]; "3.5" is an LTR-internal run, so the decimal
        separator is an INTERIOR anchor of an embedded run. Advances:
        3=10, .=5, 5=10, س=10. Pre-fix used the LOGICAL pre-'.' advance (10)
        → tab fill 80 → '.' landed at box-x 95, one glyph-width (5) short.
        The fix measures the anchor in VISUAL order (visual_pre = 10) and
        mirrors for RTL (anchor_off = 25 − 10 = 15) → fill = 100 − 10 − 15
        = 75. */
        let cw = 200.0_f32;
        let stop = 100.0_f32;
        let mut line = line_with_glyphs(
            "س\t3.5",
            &[(3, 10.0), (4, 5.0), (5, 10.0), (2, 0.0), (0, 10.0)],
        );
        apply_tabs_unbounded(
            &mut line,
            "س\t3.5",
            &[(stop, TabKind::DECIMAL_POINT, None)],
            0.0,
            ShapingDirection::Rtl,
        );

        /* Tab glyph is at visual index 3. */
        assert_close(
            line.runs[0].glyphs[3].x_advance,
            75.0,
            "RTL decimal tab fill",
        );
        /* Mathematical proof: the '.' (visual index 1) physical-left edge
        must equal the stop column box-x = content_width − stop = 100. */
        let dot_left = rtl_start_glyph_left(&line, 1, cw);
        assert_close(
            dot_left,
            cw - stop,
            "decimal separator lands at the stop column",
        );
    }

    #[test]
    fn tab_center_lands_segment_midpoint_for_rtl_embedded_ltr() {
        /* Same RTL line, Center @ 100. The midpoint is direction-symmetric
        (segment_advance / 2 from either edge), so it was already correct —
        this locks that in. segment "3.5" advance = 25, anchor_off = 12.5,
        fill = 100 − 10 − 12.5 = 77.5; the block's centre lands on the stop. */
        let cw = 200.0_f32;
        let stop = 100.0_f32;
        let mut line = line_with_glyphs(
            "س\t3.5",
            &[(3, 10.0), (4, 5.0), (5, 10.0), (2, 0.0), (0, 10.0)],
        );
        apply_tabs_unbounded(
            &mut line,
            "س\t3.5",
            &[(stop, TabKind::Center, None)],
            0.0,
            ShapingDirection::Rtl,
        );

        assert_close(
            line.runs[0].glyphs[3].x_advance,
            77.5,
            "RTL center tab fill",
        );
        /* Segment "3.5" is visual glyphs 0..3 (advance 25); its centre is at
        its left edge + 12.5 and must sit on the stop column box-x = 100. */
        let seg_center = rtl_start_glyph_left(&line, 0, cw) + 25.0 / 2.0;
        assert_close(
            seg_center,
            cw - stop,
            "segment midpoint lands at the stop column",
        );
    }

    #[test]
    fn transform_for_shape_cluster_stays_on_char_boundary() {
        /* Every cluster index in the transformed string, when
        remapped, must land on a UTF-8 char boundary in the source.
        Run a small alphabet of expanding cases and verify. */
        for src in &["Straße", "ﬁle", "ﬂip", "ﬀ", "a\tß", "ως"] {
            let (text, map) = transform_for_shape(src, true, true);
            let map = map.expect("caps path returns map");
            for &source_byte in &map {
                assert!(
                    src.is_char_boundary(source_byte as usize),
                    "source byte {source_byte} not a char boundary in {src:?}"
                );
            }
            assert_eq!(map.len(), text.len(), "map covers every transformed byte");
        }
    }

    /* ---- a span with a complex-script set (a chart's label) -------- */

    fn latin_arabic_stack() -> FontStack {
        use std::collections::HashMap;
        use std::sync::Arc;
        let face = |id: &str, bytes: &[u8]| {
            Arc::new(text_pipeline::LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
        };
        let mut faces = HashMap::new();
        faces.insert(
            "latin".to_string(),
            face(
                "latin",
                include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
            ),
        );
        faces.insert(
            "arabic".to_string(),
            face(
                "arabic",
                include_bytes!("../../../ts/fonts/Amiri-Regular.ttf"),
            ),
        );
        FontStack::from_faces(faces, "latin")
    }

    fn twin_span(len: u32) -> StyleSpan {
        StyleSpan {
            start: 0,
            end: len,
            px_size: 10.0,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: Default::default(),
        }
        .with_cs(crate::boxes::ComplexScriptAttrs {
            px_size: 20.0,
            baseline_shift_px: 0.0,
            bold: true,
            italic: false,
            font_family: None,
        })
    }

    fn twin_layout(text: &str) -> ParagraphBox {
        let fonts = latin_arabic_stack();
        layout_paragraph(ParagraphConfig {
            text,
            fonts: &fonts,
            inline_objects: &[],
            spans: &[twin_span(text.len() as u32)],
            base_direction: ShapingDirection::Ltr,
            max_width: 1000.0,
            line_height: 30.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 10.0,
            tab_stops_px: &[],
            default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        })
    }

    /// Issues #359 / #104 — one span, two attribute sets: the Latin piece
    /// shapes at the Latin size, the Arabic piece at the complex-script
    /// size with the complex-script weight (faux, no bold face loaded).
    #[test]
    fn complex_script_pieces_take_the_span_twins() {
        let text = "ab 12 \u{0628}\u{0628}";
        let para = twin_layout(text);
        let runs: Vec<_> = para.lines.iter().flat_map(|l| l.runs.iter()).collect();
        assert_eq!(runs.len(), 2, "{runs:?}");
        for r in &runs {
            let piece = &text[r.source_range.start as usize..r.source_range.end as usize];
            let cs = piece.contains('\u{0628}');
            assert_eq!(r.attrs.px_size, if cs { 20.0 } else { 10.0 }, "{piece:?}");
            assert_eq!(r.attrs.faux_bold, cs, "{piece:?}");
        }
    }

    /// A twin set equal to the Latin set is dropped: the nominal path
    /// carries no `cs` and lays out exactly as before the twins existed.
    #[test]
    fn equal_twins_collapse_to_the_latin_set() {
        let span = twin_span(4);
        let same = crate::boxes::ComplexScriptAttrs {
            px_size: span.px_size,
            baseline_shift_px: span.baseline_shift_px,
            bold: span.bold,
            italic: span.italic,
            font_family: span.font_family.clone(),
        };
        assert!(span.with_cs(same).cs.is_none());
    }

    /// Issue #707 — the greedy width probe resolves a span's face with
    /// its weight / slant, as `build_line` does (both go through
    /// `shape_stretch` since #701): a family's REAL bold file (here 30 %
    /// wider than its regular face) is what the line fit measures, so no
    /// bold line overflows its width. The probe used to resolve with
    /// `bold = italic = false` and shape the bold face afterwards.
    #[test]
    fn a_real_bold_face_is_measured_by_the_line_fit() {
        use std::collections::HashMap;
        use std::sync::Arc;
        use text_pipeline::test_fonts::{restyled, widened};
        let regular: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
        let face = |id: &str, bytes: Vec<u8>| {
            Arc::new(text_pipeline::LoadedFont::parse(id.into(), bytes).expect("font"))
        };
        let mut faces = HashMap::new();
        faces.insert("latin".to_string(), face("latin", regular.to_vec()));
        faces.insert(
            "latin-bold".to_string(),
            face("latin-bold", restyled(&widened(regular, 1300), 700, false)),
        );
        let fonts = FontStack::from_faces(faces, "latin")
            .with_priority(text_pipeline::Script::Latin, &["latin"]);
        let text = "the quick brown fox jumps over the lazy dog ".repeat(6);
        let span = StyleSpan {
            start: 0,
            end: text.len() as u32,
            px_size: 16.0,
            color: [0, 0, 0, 255],
            bold: true,
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: Default::default(),
        };
        let max_width = 300.0;
        let para = layout_paragraph(ParagraphConfig {
            text: &text,
            fonts: &fonts,
            inline_objects: &[],
            spans: std::slice::from_ref(&span),
            base_direction: ShapingDirection::Ltr,
            max_width,
            line_height: 30.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 10.0,
            tab_stops_px: &[],
            default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        assert!(para.lines.len() > 2, "{} lines", para.lines.len());
        for line in &para.lines {
            /* #702 — a wrapped line's trailing space HANGS past the
            margin; only its ink has to fit the column. */
            let (_, white) = trailing_white_space(line, &text);
            let ink = line.width - white;
            assert!(
                ink <= max_width,
                "a {ink} px line (ink) in a {max_width} px column"
            );
            for run in &line.runs {
                assert_eq!(run.font, "latin-bold");
                assert!(!run.attrs.faux_bold);
            }
        }
    }

    /* ================================================================
    Issue #329 — Word's font-derived line pitch (`FontLinePitch`).
    ================================================================ */

    /// The editor's Latin face, Noto Naskh Arabic, under their ids.
    fn substitution_stack() -> FontStack {
        use std::collections::HashMap;
        use std::sync::Arc;
        let face = |id: &str, bytes: &[u8]| {
            Arc::new(text_pipeline::LoadedFont::parse(id.into(), bytes.to_vec()).expect("font"))
        };
        let mut faces = HashMap::new();
        faces.insert(
            "liberation".to_string(),
            face(
                "liberation",
                include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf"),
            ),
        );
        faces.insert(
            "noto-naskh".to_string(),
            face(
                "noto-naskh",
                include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf"),
            ),
        );
        FontStack::from_faces(faces, "liberation")
    }

    fn family_span(len: u32, px: f32, family: Option<&str>) -> StyleSpan {
        StyleSpan {
            font_family: family.map(str::to_string),
            px_size: px,
            ..twin_span(len)
        }
        .with_cs(crate::boxes::ComplexScriptAttrs {
            px_size: px,
            baseline_shift_px: 0.0,
            bold: false,
            italic: false,
            font_family: family.map(str::to_string),
        })
    }

    fn pitch_layout(
        fonts: &FontStack,
        text: &str,
        spans: &[StyleSpan],
        line_height: f32,
        font_line: Option<FontLinePitch>,
        max_width: f32,
    ) -> ParagraphBox {
        layout_paragraph(ParagraphConfig {
            text,
            fonts,
            inline_objects: &[],
            spans,
            base_direction: ShapingDirection::Ltr,
            max_width,
            line_height,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 10.0,
            tab_stops_px: &[],
            default_tab_px: crate::tabs::DEFAULT_TAB_GRID_PT,
            font_line,
            hyphenation: None,
            breaks: Default::default(),
        })
    }

    const SINGLE: FontLinePitch = FontLinePitch {
        multiple: 1.0,
        at_least: 0.0,
        empty: (9.0, 3.0),
    };

    /// A line is as tall as its face says under Word's rule — Liberation
    /// Sans (Arial's metrics): 1.149 em, its 67-unit external leading above
    /// the ascent — never the configured `line_height`; a multiple scales
    /// it, the baseline stays where it is ([`crate::line_pitch`]);
    /// `atLeast` floors it.
    #[test]
    fn font_pitch_takes_the_line_height_from_the_face() {
        let fonts = substitution_stack();
        let text = "Word line pitch";
        let spans = [family_span(text.len() as u32, 20.0, Some("liberation"))];
        let single = pitch_layout(&fonts, text, &spans, 99.0, Some(SINGLE), 1000.0);
        let l = &single.lines[0];
        let (ascent, descent) = (20.0 * 1921.0 / 2048.0, 20.0 * 434.0 / 2048.0);
        assert!((l.height - (ascent + descent)).abs() < 1e-3, "{}", l.height);
        assert!((l.baseline - ascent).abs() < 1e-3);
        assert!((single.size.height - l.height).abs() < 1e-3);

        let double = pitch_layout(
            &fonts,
            text,
            &spans,
            99.0,
            Some(FontLinePitch {
                multiple: 2.0,
                ..SINGLE
            }),
            1000.0,
        );
        let d = &double.lines[0];
        assert!((d.height - 2.0 * l.height).abs() < 1e-3);
        assert!((d.baseline - ascent).abs() < 1e-3, "extra space below");
        assert!((d.spare - l.height).abs() < 1e-3, "{}", d.spare);

        let floored = pitch_layout(
            &fonts,
            text,
            &spans,
            99.0,
            Some(FontLinePitch {
                at_least: 40.0,
                ..SINGLE
            }),
            1000.0,
        );
        assert!((floored.lines[0].height - 40.0).abs() < 1e-3);
        /* The configured model is untouched by the field's existence. */
        let configured = pitch_layout(&fonts, text, &spans, 30.0, None, 1000.0);
        assert!((configured.lines[0].height - 30.0).abs() < 1e-3);
    }

    /// Each line takes its OWN runs' metrics (a wrapped paragraph whose
    /// second line holds only Arabic is taller there), and a line with no
    /// text run — the empty paragraph — takes `FontLinePitch::empty`.
    #[test]
    fn font_pitch_is_per_line_and_empty_lines_take_the_mark() {
        let fonts = substitution_stack();
        let text = "Latin words here \u{0646}\u{0635} \u{0639}\u{0631}\u{0628}\u{064A}";
        let spans = [family_span(text.len() as u32, 20.0, None)];
        let para = pitch_layout(&fonts, text, &spans, 99.0, Some(SINGLE), 140.0);
        assert!(para.lines.len() >= 2, "{} lines", para.lines.len());
        /* Liberation Sans 1.149 em; Noto Naskh Arabic 1.703 em
        (USE_TYPO_METRICS). */
        let (latin_h, arabic_h) = (20.0 * 2355.0 / 2048.0, 20.0 * 1.703);
        let (mut latin_only, mut with_arabic) = (0, 0);
        for line in &para.lines {
            if line.runs.iter().any(|r| r.font == "noto-naskh") {
                with_arabic += 1;
                assert!((line.height - arabic_h).abs() < 1e-2, "{}", line.height);
            } else {
                latin_only += 1;
                assert!((line.height - latin_h).abs() < 1e-2, "{}", line.height);
            }
        }
        assert!(
            latin_only > 0 && with_arabic > 0,
            "{} lines",
            para.lines.len()
        );

        let empty = pitch_layout(&fonts, "", &[], 99.0, Some(SINGLE), 140.0);
        assert_eq!(empty.lines.len(), 1);
        assert!((empty.lines[0].height - 12.0).abs() < 1e-3);
        assert!((empty.lines[0].baseline - 9.0).abs() < 1e-3);
        assert!((empty.size.height - 12.0).abs() < 1e-3);
    }

    /// A substituted family whose row names the original's metric clone
    /// (Arabic text in a run named Arial: shaped with the Naskh substitute,
    /// laid out with Arial's — Liberation Sans's — line height, as Word
    /// lays it out with Arial) carries `metrics_font`, and the font pitch
    /// measures that face.
    #[test]
    fn a_metrics_clone_sizes_a_substituted_run() {
        let fonts = substitution_stack();
        let text = "\u{0646}\u{0635} \u{0639}\u{0631}\u{0628}\u{064A}";
        let spans = [family_span(text.len() as u32, 20.0, Some("arial"))];
        let para = pitch_layout(&fonts, text, &spans, 99.0, Some(SINGLE), 1000.0);
        let run = &para.lines[0].runs[0];
        assert_eq!(run.font, "noto-naskh");
        assert_eq!(run.metrics_font.as_deref(), Some("liberation"));
        assert!((para.lines[0].height - 20.0 * 2355.0 / 2048.0).abs() < 1e-3);
        /* Issue #474 — no face here measures like "Simplified Arabic": its
        own published line height, by its name. */
        let spans = [family_span(
            text.len() as u32,
            20.0,
            Some("simplified-arabic"),
        )];
        let para = pitch_layout(&fonts, text, &spans, 99.0, Some(SINGLE), 1000.0);
        let run = &para.lines[0].runs[0];
        assert_eq!(run.font, "noto-naskh");
        assert_eq!(run.metrics_font.as_deref(), Some("Simplified Arabic"));
        assert!((para.lines[0].height - 20.0 * 3395.0 / 2048.0).abs() < 1e-3);
        /* The Naskh face by its own name: its own. */
        let spans = [family_span(text.len() as u32, 20.0, Some("noto-naskh"))];
        let para = pitch_layout(&fonts, text, &spans, 99.0, Some(SINGLE), 1000.0);
        assert_eq!(para.lines[0].runs[0].metrics_font, None);
        assert!((para.lines[0].height - 20.0 * 1.703).abs() < 1e-2);
    }
}

/// Issue #357 — run-content elements in the composer.
#[cfg(test)]
#[path = "run_content_layout_tests.rs"]
mod run_content_layout_tests;

/* Issues #862 / #275 — the drawn check box, a legacy list's text. */
#[cfg(test)]
#[path = "check_box_tests.rs"]
mod check_box_tests;

/* Issue #1014 — a legacy list's entry is set like any text. */
#[cfg(test)]
#[path = "form_list_tests.rs"]
mod form_list_tests;

/* Issue #730 — symbol-font runs and markers in the line composer. */
#[cfg(test)]
#[path = "symbol_font_layout_tests.rs"]
mod symbol_font_layout_tests;

/// Issues #700 / #701 — Kashida junctions and shaping across style seams.
#[cfg(test)]
#[path = "arabic_shaping_tests.rs"]
mod arabic_shaping_tests;

/// Issue #1159 — how many Kashida strokes a line holds.
#[cfg(test)]
#[path = "kashida_stroke_tests.rs"]
mod kashida_stroke_tests;

#[cfg(test)]
#[path = "long_word_tests.rs"]
mod long_word_tests;

/// Issues #1293 / #1287 — what a letter of a word longer than its line costs.
#[cfg(test)]
#[path = "word_cost_tests.rs"]
mod word_cost_tests;
