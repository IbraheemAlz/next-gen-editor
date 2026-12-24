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
    LineBox, LineHyphen, LineSegment, MarkerBox, ParagraphBox, Point, PositionedGlyph, Size,
    SpanFace, StyleSpan, TabLeaderKind, TextAttrs, VisualRun,
};
use crate::hyphen::{append_break_hyphen, break_hyphen_advance, ends_at_soft_hyphen};
use crate::watchdog::DegradeReason;
use std::borrow::Cow;
use std::mem::take;
use text_pipeline::{
    Alignment, FontStack, JustifyMode, ParagraphBidi, Script, ShapingDirection, SymbolFont,
    break_opportunities, grapheme_boundaries,
    justify::is_arabic_codepoint,
    justify_kashida::{JoinRole, KashidaPriority, join_role, kashida_point},
    segment_by_script_class, shape_text,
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
    Image {
        rel_id: String,
        /// Issue #191 — the frame of a cropped, turned or mirrored picture;
        /// the owning `width_px` / `height_px` are then what the line
        /// reserves for it: the turned frame's bounding box.
        frame: Option<crate::boxes::PictureFrame>,
    },
    NoteMarker {
        text: String,
        anchor: Option<engine::NoteAnchor>,
    },
    /// Issue #69 — a FLOATING image (`<wp:anchor>`). The sentinel glyph
    /// reserves no width; `width_px` / `height_px` on the owning
    /// [`InlineObjectInfo`] are the object's own extent, carried to the
    /// paginator through [`crate::boxes::FloatGlyph`] together with the
    /// frame-relative positioning `spec`.
    FloatingImage {
        rel_id: String,
        /// Issue #191 — crop, rotation and flips; `width_px` / `height_px`
        /// stay the unrotated frame.
        framing: engine::ImageFraming,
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
    },
    /// Issue #357 — a `<w:sym>`: the sentinel shapes as `text` (the
    /// symbol's Unicode equivalent, `engine::run_content::symbol_char`)
    /// at the run's size, in the run's face when it covers the character,
    /// else in the first loaded face that does. One caret stop.
    Symbol { text: String },
    /// Issue #357 — a `<w:ptab>`: the sentinel is a tab whose stop is
    /// fixed by the margins / indents (`apply_tab_advances` resolves it),
    /// never by the paragraph's tab stops.
    PositionalTab {
        alignment: engine::run_content::PTabAlignment,
        relative_to: engine::run_content::PTabRelativeTo,
        leader: engine::run_content::PTabLeader,
    },
}

/// Issue #80 — note markers shape at this fraction of the span size…
pub const NOTE_MARK_SCALE: f32 = 0.65;
/// …raised by this fraction of the span size above the baseline (the
/// same superscript geometry `<w:vertAlign w:val="superscript"/>` uses).
pub const NOTE_MARK_RAISE: f32 = 0.33;
/// UTF-8 length of the U+FFFC anchor sentinel.
const SENTINEL_LEN: u32 = 3;

/// `true` for the objects whose sentinel shapes as a piece of its own:
/// note markers (issue #80), symbols and positional tabs (issue #357).
fn is_own_piece(kind: &InlineObjectInfoKind) -> bool {
    matches!(
        kind,
        InlineObjectInfoKind::NoteMarker { .. }
            | InlineObjectInfoKind::Symbol { .. }
            | InlineObjectInfoKind::PositionalTab { .. }
    )
}

/// The note marker / symbol anchored exactly at paragraph byte `at`.
fn note_marker_at(objects: &[InlineObjectInfo], at: u32) -> Option<&InlineObjectInfo> {
    objects.iter().find(|o| o.at == at && is_own_piece(&o.kind))
}

/// Byte offset of the first note-marker / symbol anchor strictly inside
/// `(from, before)`, so a text piece can be cut in front of it.
fn next_note_marker_start(objects: &[InlineObjectInfo], from: u32, before: u32) -> Option<u32> {
    objects
        .iter()
        .filter(|o| is_own_piece(&o.kind) && o.at > from && o.at < before)
        .map(|o| o.at)
        .min()
}

/// Issue #767 — the picture / text box whose U+FFFC sentinel a TEXT glyph
/// at paragraph byte `at` stands for. Note markers, symbols and positional
/// tabs are pieces of their own ([`is_own_piece`]) and never reach a text
/// glyph.
fn sentinel_object(objects: &[InlineObjectInfo], at: u32) -> Option<&InlineObjectInfo> {
    objects.iter().find(|info| {
        info.at == at
            && matches!(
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

/// Issue #357 — the positional tab anchored exactly at paragraph byte `at`.
fn positional_tab_at(objects: &[InlineObjectInfo], at: usize) -> Option<&InlineObjectInfo> {
    objects.iter().find(|o| {
        o.at as usize == at && matches!(o.kind, InlineObjectInfoKind::PositionalTab { .. })
    })
}

/// Issue #357 — the face a symbol draws in (the span's own face when it
/// covers the character, else the first loaded face that does) and its
/// font id, with the text it draws: a character no loaded face has draws
/// [`engine::run_content::UNKNOWN_SYMBOL`] instead (a visible stand-in,
/// never an invisible missing glyph).
fn symbol_face<'f>(
    fonts: &'f FontStack,
    text: &str,
    run_face: (&'f text_pipeline::FontId, &'f text_pipeline::LoadedFont),
) -> (
    &'f text_pipeline::FontId,
    &'f text_pipeline::LoadedFont,
    Cow<'static, str>,
) {
    let covering = |ch: char| {
        if run_face.1.covers(ch) {
            Some(run_face)
        } else {
            fonts.resolve_covering(ch)
        }
    };
    let Some(ch) = text.chars().next() else {
        return (run_face.0, run_face.1, Cow::Borrowed(""));
    };
    if let Some((id, face)) = covering(ch) {
        return (id, face, Cow::Owned(text.to_string()));
    }
    let stand_in = engine::run_content::UNKNOWN_SYMBOL;
    let (id, face) = covering(stand_in).unwrap_or(run_face);
    (id, face, Cow::Owned(stand_in.to_string()))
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
    /// Phase 4 list marker text (`"1."`, `"a)"`, `"•"`). `None` for non-list
    /// paragraphs. Shaped against the first available font in
    /// [`Self::fonts`] at [`Self::px_size_for_marker`] and laid out in
    /// the leading-edge gutter (before the first line for LTR; after for
    /// RTL).
    pub marker_text: Option<String>,
    /// Pixel size for shaping the marker. Matches the body font size by
    /// default at the engine-wasm boundary.
    pub px_size_for_marker: f32,
    /// Audit gap A.M3 — `<w:pPr><w:tabs>` custom stops in
    /// paragraph-content-relative layout px, paired with the stop's
    /// geometric kind. Empty ⇒ the line builder falls back to the
    /// default 0.5-inch grid (`DEFAULT_TAB_GRID_PT`). `Clear` entries
    /// are filtered out by the engine-wasm adapter before reaching us.
    /// L2.1 (#6) — non-`Left` kinds (Center/Right/Decimal) trigger the
    /// shape-then-place pass in `apply_tab_advances`.
    pub tab_stops_px: &'a [TabStopPx],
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
}

/// Issue #329 — Word's line pitch for a paragraph of a `.docx` document
/// (`<w:spacing w:lineRule>` `auto` / `atLeast`; `exact` stays on the
/// configured pitch): a line's single height is the largest
/// `ascent + line gap` plus the largest `descent` among its runs' faces
/// (each run's [`VisualRun::metrics_font`], else its own face), at the
/// run's size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FontLinePitch {
    /// `lineRule="auto"` multiple (`w:line / 240`); `1.0` is single.
    pub multiple: f32,
    /// `lineRule="atLeast"` floor in layout px; `0.0` for `auto`.
    pub at_least: f32,
    /// `(ascent + line gap, descent)` in layout px of one line in the
    /// paragraph MARK's face at its size: what sizes a line with no text
    /// run — an empty paragraph, a doubled soft break — and, issue #463,
    /// what the paragraph's LAST line holds besides its text (Word sizes
    /// the last line by the pilcrow too, so a smaller mark never props it
    /// up past its text and a larger one raises it).
    pub empty: (f32, f32),
}

/// L2.1 (#6) — geometric kind of a single custom tab stop. Mirrors
/// `engine::TabKind` minus `Clear` (which the engine-wasm adapter
/// strips before reaching the layout pass). Kept local to the layout
/// crate so `engine` does not leak into `ParagraphConfig`'s public API.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TabKind {
    /// Tab cursor jumps to the stop; the following text lands flush
    /// against its left edge. Word's default and the only kind honoured
    /// before L2.1.
    #[default]
    Left,
    /// Following text's midpoint lands at the stop.
    Center,
    /// Following text's right edge lands at the stop.
    Right,
    /// Following text's decimal separator (`.` or `,`) lands at the
    /// stop. Falls back to `Right` semantics when the segment contains
    /// no separator.
    Decimal,
}

/// One custom tab stop at the layout boundary: position (paragraph-
/// content-relative layout px), geometric kind, and — issue #81 — the
/// optional leader the renderer fills the tab's advance with.
pub type TabStopPx = (f32, TabKind, Option<TabLeaderKind>);

/// Audit gap A.M3 — default tab grid in layout pt at scale=1. Word's
/// "default tab stops" knob (`<w:settings><w:defaultTabStop>`) defaults
/// to 720 twips = 36 pt = ½ inch; the line builder steps in 36-pt
/// increments whenever no custom stop in the paragraph's tab list
/// fits. Grid stops are always `TabKind::Left` — Word does not allow
/// kind overrides on default-grid stops.
pub const DEFAULT_TAB_GRID_PT: f32 = 36.0;

/// Lay out `cfg.text` into a [`ParagraphBox`] with positioned lines.
///
/// The returned box has `origin == (0, 0)`; the page assembler sets the
/// paragraph's position when stacking it onto a `PageBox`.
pub fn layout_paragraph(cfg: ParagraphConfig<'_>) -> ParagraphBox {
    layout_paragraph_in(cfg, None)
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
    layout_paragraph_in(cfg, Some(start..end))
}

fn layout_paragraph_in(
    cfg: ParagraphConfig<'_>,
    fragment: Option<std::ops::Range<usize>>,
) -> ParagraphBox {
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
    /* Issue #760 — every line is broken, justified and aligned in ITS
    width: the first line's is narrowed (widened) by the first-line
    (hanging) indent. */
    let widths = LineWidths::of(&cfg, content_width);
    let mut composed = match &fragment {
        None => compose_lines_with_width(&cfg, widths),
        Some(range) => compose_fragment_with_width(&cfg, widths, range.clone()),
    };

    /* Audit gap A.M3 / L2.1 (#6) — geometric tab stops. Pass runs
    BEFORE justify so post-fix advances are baked into `line.width`
    and justify sees a clean total. Each tab character (U+0009) in a
    glyph's source cluster has its advance overridden so the next
    glyph lands at the requested stop. Custom stops carry a
    `TabKind` (`Left`/`Center`/`Right`/`Decimal`); the helper does
    shape-then-place for the non-Left kinds. Falls back to the
    default half-inch grid (`DEFAULT_TAB_GRID_PT`, always `Left`).
    The pen starts at the line's leading-edge indent so it tracks
    paragraph-content-relative coordinates — tab stops (also
    paragraph-content-relative) compare directly without a transform. */
    /* Tab stops resolve in the LOGICAL frame: the pen measures reading-order
    distance from the content's LEADING edge, and `tab_stops_px` are stored
    content-edge-relative (0 = the margin, before any indent — Word's ruler
    convention). The first glyph sits at the `<w:start>` (leading) indent, so
    the pen base is `indent_start_px` in BOTH directions.

    This pairs with the per-direction `leading_off` chosen below
    (`indent_start` for LTR, `indent_end` for RTL) by a cancellation that is
    load-bearing — DO NOT "simplify" the pen base back to `indent_end` for
    RTL. For RTL Start alignment a logical position `q` maps to
    `box_x = leading_off + content_width + pen_base − q`, and
    `indent_end + (max_width − indent_start − indent_end) + indent_start
    == max_width`, so the stop at content-relative `p` lands at
    `box_x = max_width − p` regardless of how the start/end indents split.
    The pre-fix code used `indent_end_px` as the RTL base, which only agreed
    with `leading_off` when the indents were symmetric. */
    let pre_alignment_leading_off = cfg.indent_start_px;
    for (line, _) in composed.iter_mut() {
        apply_tab_advances_in(
            line,
            cfg.text,
            cfg.tab_stops_px,
            pre_alignment_leading_off,
            cfg.base_direction,
            PTabFrame::of(&cfg),
        );
    }

    /* Justify every line except the last and any hard-broken (overflow) line. */
    if cfg.alignment == Alignment::Justify {
        let last = composed.len().saturating_sub(1);
        for (i, (line, broke)) in composed.iter_mut().enumerate() {
            /* Issue #460 — a fragment's last line is the paragraph's last
            only when the fragment ends the paragraph. */
            if (i == last && ends_paragraph) || !*broke {
                continue;
            }
            justify_line(
                line,
                widths.avail(i + first_line_index),
                cfg.text,
                cfg.fonts,
            );
        }
    }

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
    let last_line = composed.len().saturating_sub(1);
    for (i, (mut line, broke)) in composed.into_iter().enumerate() {
        let (ascent, descent) = line_extents(
            &line,
            cfg.fonts,
            cfg.line_height,
            cfg.line_height_exact,
            cfg.font_line.as_ref(),
            i == last_line && ends_paragraph,
        );
        /* First-line indent / hanging: hanging shifts the first line *back*
        toward the leading edge; firstLine shifts it *forward* into the body.
        Both already in layout px. Subsequent lines — soft-wrapped OR forced
        by a soft break (Shift+Enter) — hug `leading_off` (the Golden Rule;
        see `first_line_offset_px`). Issue #460 — a fragment that does not
        start the paragraph has no first line. Issue #760 — the line was
        broken in this same `avail`. */
        let first_line_extra = widths.offset(i + first_line_index);
        let avail = widths.avail(i + first_line_index);
        /* Issue #702 — the white space a wrapped line ends with hangs past
        the trailing margin: only the ink is aligned. */
        let hang = hanging_advance(&line, cfg.text, broke, avail);
        let inner_origin =
            alignment_origin_x(line.width, hang, avail, line.alignment, cfg.base_direction);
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
        line.origin = Point {
            x: leading_off + first_line_origin_shift + inner_origin,
            y,
        };
        line.baseline = ascent;
        line.height = ascent + descent;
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
        let inner_origin = alignment_origin_x(
            0.0,
            0.0,
            widths.avail(first_line_index),
            cfg.alignment,
            cfg.base_direction,
        );
        let first_line_origin_shift = if rtl {
            0.0
        } else {
            widths.offset(first_line_index)
        };
        let (baseline, height) = crate::mark::empty_line_extents(
            cfg.fonts,
            cfg.spans.first(),
            rtl,
            cfg.line_height,
            cfg.line_height_exact,
        );
        let mut line = LineBox {
            origin: Point {
                x: leading_off + first_line_origin_shift + inner_origin,
                y: 0.0,
            },
            baseline,
            height,
            width: 0.0,
            runs: Vec::new(),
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
        if let Some(pitch) = cfg.font_line.as_ref()
            && !cfg.line_height_exact
        {
            let (a, d) = font_line_extents(&line, cfg.fonts, pitch, true);
            line.baseline = a;
            line.height = a + d;
        }
        y = line.height;
        lines.push(line);
    }
    let height = y;
    /* Phase 4 — list marker (`"1."`, `"a)"`, `"•"`). Shape against the
    base-direction script's preferred face at `px_size_for_marker`, then
    park it in the leading-edge gutter aligned to the first line's
    baseline. Positioned but not justified, not selectable, not part of
    line layout — purely a side-car run. Issue #460 — only the fragment
    that starts the paragraph carries it. */
    let marker = if starts_paragraph {
        build_marker(&cfg, lines.first())
    } else {
        None
    };
    let _ = trailing_off;
    ParagraphBox {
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
        keep_next: false,
        flow: crate::boxes::ParaFlow::default(),
        review_mark: None,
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
    /// remainder of the paragraph was composed ignoring its cutouts.
    pub degraded: Option<DegradeReason>,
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
    if cutouts.is_empty() || cfg.text.is_empty() {
        return WrappedParagraph {
            paragraph: layout_paragraph(cfg),
            degraded: None,
        };
    }
    use crate::wrap::{MIN_SEGMENT_LINE_HEIGHTS, next_band_edge, segments_for_band};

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
    let band_h = if cfg.line_height > 0.5 {
        cfg.line_height
    } else {
        12.0
    };
    let min_seg = MIN_SEGMENT_LINE_HEIGHTS * band_h;
    let breaks = break_opportunities(cfg.text);
    let soft = soft_break_segments(cfg.text);
    let bidi = paragraph_bidi(&cfg);

    let mut lines: Vec<LineBox> = Vec::new();
    let mut y = 0.0_f32;
    let mut soft_idx = 0_usize;
    let mut start = soft[0].0;
    /* Defensive cap (see the doc comment): past it the cutouts are
    ignored and the outcome reports `FloatWrapCapped`. */
    let mut bands = 0_usize;
    let mut capped = false;
    while soft_idx < soft.len() {
        bands += 1;
        let ignore_cuts = bands > band_cap;
        capped |= ignore_cuts;
        let cuts: &[crate::wrap::WrapCutout] = if ignore_cuts { &[] } else { cutouts };
        /* Issue #760 — the same first-line offset the unwrapped composer
        breaks with (`LineWidths`). */
        let fl = widths.offset(lines.len());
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
            &cfg,
            &bidi,
            &breaks,
            &soft,
            soft_idx,
            start,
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
                    &cfg,
                    &bidi,
                    &breaks,
                    &soft,
                    soft_idx,
                    start,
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
        lines.extend(band.lines);
    }

    let marker = build_marker(&cfg, lines.first());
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
        keep_next: false,
        flow: crate::boxes::ParaFlow::default(),
        review_mark: None,
    };
    WrappedParagraph {
        paragraph,
        degraded: capped.then_some(DegradeReason::FloatWrapCapped),
    }
}

/// Issue #82 — one composed band of [`layout_paragraph_wrapped`]: its
/// finished lines (geometry set), total height, and the composer cursor
/// after it.
struct Band {
    lines: Vec<LineBox>,
    all: Vec<LineSegment>,
    height: f32,
    soft_idx: usize,
    start: usize,
}

/// Issue #82 — compose the band at `y` (queried `query_h` tall) inside the
/// physical content range `content`. Pure: the caller commits the cursor.
/// `None` when no segment is usable or nothing fit (the caller skips to
/// the next cutout edge).
#[allow(clippy::too_many_arguments)]
fn compose_band(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    breaks: &[usize],
    soft: &[(usize, usize)],
    mut soft_idx: usize,
    mut start: usize,
    content: (f32, f32),
    cuts: &[crate::wrap::WrapCutout],
    y: f32,
    query_h: f32,
    min_seg: f32,
) -> Option<Band> {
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
    let mut band: Vec<(LineBox, bool, usize, LineSegment)> = Vec::new();
    let mut ended_paragraph = false;
    for &(si, seg) in &usable {
        let (_, hi) = soft[soft_idx];
        let (end, broke, hyphen) = if start >= hi {
            /* An empty hard segment (doubled / edge soft break): one
            zero-width placeholder line for the caret. */
            (hi, false, LineHyphen::None)
        } else {
            match fit_segment_line(cfg, bidi, breaks, start, hi, seg.width(), full) {
                Some(fit) => fit,
                None => continue,
            }
        };
        let mut line = build_line(cfg, bidi, start, end);
        if !hyphen.is_none() {
            append_break_hyphen(&mut line, cfg.fonts, end, hyphen);
        }
        band.push((line, broke, si, seg));
        start = end;
        if start >= hi {
            /* The hard segment is exhausted: the next one (after a U+2028
            soft break) starts on a fresh band, like a line break in Word;
            the paragraph's last one ends the text. */
            soft_idx += 1;
            match soft.get(soft_idx) {
                Some(&(lo, _)) => start = lo,
                None => ended_paragraph = true,
            }
            break;
        }
    }
    if band.is_empty() {
        return None;
    }
    let last_in_band = band.len() - 1;
    let mut ascent = 0.0_f32;
    let mut descent = 0.0_f32;
    let mut laid: Vec<LineBox> = Vec::with_capacity(band.len());
    for (k, (mut line, broke, si, seg)) in band.into_iter().enumerate() {
        apply_tab_advances_in(
            &mut line,
            cfg.text,
            cfg.tab_stops_px,
            cfg.indent_start_px,
            cfg.base_direction,
            PTabFrame::of(cfg),
        );
        let paragraph_last = ended_paragraph && k == last_in_band;
        if cfg.alignment == Alignment::Justify && broke && !paragraph_last {
            justify_line(&mut line, seg.width(), cfg.text, cfg.fonts);
        }
        let (a, d) = line_extents(
            &line,
            cfg.fonts,
            cfg.line_height,
            cfg.line_height_exact,
            cfg.font_line.as_ref(),
            paragraph_last,
        );
        ascent = ascent.max(a);
        descent = descent.max(d);
        /* Issue #702 — see `layout_paragraph`. */
        let hang = hanging_advance(&line, cfg.text, broke, seg.width());
        let inner = alignment_origin_x(
            line.width,
            hang,
            seg.width(),
            line.alignment,
            cfg.base_direction,
        );
        line.origin = Point {
            x: seg.x0 + inner,
            y,
        };
        /* A band no cutout touched keeps the pre-#82 shape (no segment
        list): only genuinely cut bands carry their ranges. */
        if !full {
            line.segments = all.clone();
            line.segment = si;
        }
        laid.push(line);
    }
    for line in &mut laid {
        line.baseline = ascent;
        line.height = ascent + descent;
    }
    Some(Band {
        lines: laid,
        all,
        height: ascent + descent,
        soft_idx,
        start,
    })
}

/// Issue #82 — greedy fit of ONE line starting at `start` into a segment
/// `width` px wide, never past the hard-segment end `hi`. Returns the
/// line end, whether it ended at a break opportunity (`true`, the
/// justify-eligible case) rather than at `hi`, and the break hyphen the
/// line draws (issue #335: a break right after a U+00AD). `None` when not
/// even the first word fits and `force` is off (a cut band: the caller
/// tries the next segment / band). With `force` (a full-width band) an
/// overlong word is broken at a character boundary, like
/// [`compose_width_lines`].
fn fit_segment_line(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    breaks: &[usize],
    start: usize,
    hi: usize,
    width: f32,
    force: bool,
) -> Option<(usize, bool, LineHyphen)> {
    let mut last_fit = start;
    let mut seg_from = start;
    let mut acc = 0.0_f32;
    let mut overflow = false;
    for &b in breaks {
        if b <= start || b > hi {
            continue;
        }
        let w = measure_text(
            cfg.fonts,
            &cfg.text[seg_from..b],
            seg_from as u32,
            cfg.spans,
            cfg.base_direction,
            cfg.inline_objects,
        );
        if segment_fits(cfg, width, acc, seg_from, b, w) {
            acc += w;
            seg_from = b;
            /* Issue #335 — see `compose_width_lines`. */
            if !ends_at_soft_hyphen(cfg.text, b)
                || acc + break_hyphen_advance(cfg, start, b) <= width
            {
                last_fit = b;
            }
        } else {
            overflow = true;
            break;
        }
    }
    if !overflow && last_fit < hi {
        let w = measure_text(
            cfg.fonts,
            &cfg.text[seg_from..hi],
            seg_from as u32,
            cfg.spans,
            cfg.base_direction,
            cfg.inline_objects,
        );
        if segment_fits(cfg, width, acc, seg_from, hi, w) {
            last_fit = hi;
        }
    }
    if last_fit >= hi {
        return Some((hi, false, LineHyphen::None));
    }
    if last_fit > start {
        let hyphen = if ends_at_soft_hyphen(cfg.text, last_fit) {
            LineHyphen::Soft
        } else {
            LineHyphen::None
        };
        return Some((last_fit, true, hyphen));
    }
    if force {
        let next_break = breaks
            .iter()
            .copied()
            .find(|&b| b > start && b <= hi)
            .unwrap_or(hi);
        return Some((
            char_break_fit_width(cfg, bidi, start, next_break, width),
            true,
            LineHyphen::None,
        ));
    }
    None
}

/// Issue #778 — the marker sits in the LEADING gutter, measured from the
/// leading edge by the logical start indent (`indent_start_px`) in both
/// directions: an LTR text column starts `start` from the left edge, an
/// RTL one ends `start` from the right edge (the line placement above),
/// so an RTL marker is mirrored into the right-hand hanging gutter. (The
/// RTL path used to take the END indent — the physical-left inset — so
/// the marker landed inside the text of a list item.)
fn build_marker(cfg: &ParagraphConfig<'_>, first_line: Option<&LineBox>) -> Option<MarkerBox> {
    let leading_off = cfg.indent_start_px;
    let text = cfg.marker_text.as_deref()?;
    if text.is_empty() {
        return None;
    }
    let first = first_line?;
    let direction = cfg.base_direction;
    let script = match direction {
        ShapingDirection::Rtl => Script::Arabic,
        ShapingDirection::Ltr => Script::Latin,
    };
    let (mut font_id, mut face, _synth) = cfg.fonts.resolve(script, None, false, false)?;
    /* Issue #68 — list markers (`•`, `◦`, `▪`, and letter/roman/decimal
    numbers) are universal, direction-neutral symbols; Word paints the
    same glyph regardless of paragraph direction. Resolving by base
    direction alone routes an RTL paragraph's marker through an
    Arabic-script face (Amiri / NotoNaskhArabic) that lacks the hollow /
    filled bullet codepoints, so it shapes to `.notdef` and vanishes.
    Keep the direction-derived face (an Arabic-Indic numbered marker
    genuinely needs it), but if it doesn't cover the marker's leading
    glyph, swap in any loaded face that does. */
    if let Some(marker_char) = text.chars().next()
        && !face.covers(marker_char)
        && let Some((fb_id, fb_face)) = cfg.fonts.resolve_covering(marker_char)
    {
        font_id = fb_id;
        face = fb_face;
    }
    /* Issue #730 — a marker character no loaded face draws (a Wingdings
    check mark mapped to U+2714 while the editor ships no Dingbats face)
    paints the visible stand-in instead of vanishing; the marker's TEXT
    (`MarkerBox::text`, what the PDF structure tree reads) stays the
    character itself. */
    let draw_text: Cow<'_, str> = if text.chars().all(|c| face.covers(c)) {
        Cow::Borrowed(text)
    } else {
        let stand_in = engine::run_content::UNKNOWN_SYMBOL;
        Cow::Owned(
            text.chars()
                .map(|c| {
                    if face.covers(c) || !face.covers(stand_in) {
                        c
                    } else {
                        stand_in
                    }
                })
                .collect(),
        )
    };
    let shaped = shape_text(face, &draw_text, direction, cfg.px_size_for_marker);
    let glyphs: Vec<PositionedGlyph> = shaped
        .glyphs
        .iter()
        .map(|g| PositionedGlyph {
            id: g.glyph_id as u16,
            cluster: g.cluster,
            x_advance: g.x_advance,
            y_advance: g.y_advance,
            x_offset: g.x_offset,
            y_offset: g.y_offset,
            synthetic: false,
            inline_image_rel_id: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            inline_picture: None,
            float: None,
            leader: None,
        })
        .collect();
    let width = glyphs.iter().map(|g| g.x_advance).sum::<f32>();
    /* Small visual gap between the marker and the body text — the OOXML
    `<w:suff>` element controls this in Word; Phase 4 ships a fixed
    em-fraction so the marker doesn't kiss the first glyph. */
    let gap = cfg.px_size_for_marker * 0.5;
    let rtl = matches!(direction, ShapingDirection::Rtl);
    /* Issue #50 — when the paragraph carries a hanging gutter, the marker's
    LEADING edge sits at `start − hanging` (Word's inline-marker position);
    the text lines all sit at the start indent, so marker and body cannot
    collide. Without a gutter, fall back to hugging the first line's leading
    edge with a fixed em-fraction gap (the pre-#50 behaviour: LTR trailing
    edge at `leading_off − gap`; RTL leading edge at
    `max_width − leading_off + gap`). */
    let gutter = cfg.hanging_indent_px;
    /* Overflow guard — a marker wider than the gutter ("viii.", "100.")
    would bleed past the text's leading edge; text lines cannot move (they
    are pinned at the start indent), so the marker shifts AWAY from the
    text instead, keeping a small air gap. `min_gap` is an eighth of an em
    so the common stock case (18 pt gutter, "1." at body size) keeps its
    Word-exact `start − hanging` position untouched. */
    let min_gap = cfg.px_size_for_marker * 0.125;
    let origin_x = if rtl {
        if gutter > 0.0 {
            (cfg.max_width - leading_off + gutter - width)
                .max(cfg.max_width - leading_off + min_gap)
        } else {
            cfg.max_width - leading_off + gap
        }
    } else if gutter > 0.0 {
        (leading_off - gutter)
            .min(leading_off - width - min_gap)
            .max(0.0)
    } else {
        (leading_off - gap - width).max(0.0)
    };
    let origin_y = first.origin.y;
    Some(MarkerBox {
        origin: Point {
            x: origin_x,
            y: origin_y,
        },
        baseline: first.baseline,
        run: VisualRun {
            glyphs,
            font: font_id.clone(),
            direction,
            source_range: 0..0,
            attrs: TextAttrs {
                px_size: cfg.px_size_for_marker,
                color: [0, 0, 0, 255],
                bg_color: None,
                underline: engine::UnderlineStyle::None,
                strike: false,
                faux_bold: false,
                faux_italic: false,
                baseline_shift_px: 0.0,
            },
            metrics_font: None,
            reads_as: None,
        },
        width,
        text: text.to_string(),
    })
}

/// Adapter that lets the indent-aware path call `compose_lines` with the
/// paragraph's per-line widths (issue #760, [`LineWidths`]). The scoped
/// config drops the indents and the marker: the composer reads every
/// line's width from `widths`, never from the config.
fn compose_lines_with_width(cfg: &ParagraphConfig<'_>, widths: LineWidths) -> Vec<(LineBox, bool)> {
    let scoped = ParagraphConfig {
        max_width: widths.content,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        ..*cfg
    };
    compose_lines(&scoped, widths)
}

/// Issue #460 — [`compose_lines_with_width`] over the fragment `range`
/// only (see [`layout_paragraph_fragment`]): every soft-break segment is
/// clipped to the fragment; an empty segment (a blank soft-break line)
/// belongs to it when its byte lies in `range.start ..= range.end`, a
/// non-empty one only by a non-empty overlap. A fragment that ends inside
/// a segment ended at a width break there, so its last line counts as
/// broken (justified like any mid-paragraph line). Issue #760 — only a
/// fragment that starts the paragraph has a first line.
fn compose_fragment_with_width(
    cfg: &ParagraphConfig<'_>,
    widths: LineWidths,
    range: std::ops::Range<usize>,
) -> Vec<(LineBox, bool)> {
    let scoped = ParagraphConfig {
        max_width: widths.content,
        indent_start_px: 0.0,
        indent_end_px: 0.0,
        first_line_indent_px: 0.0,
        hanging_indent_px: 0.0,
        marker_text: None,
        ..*cfg
    };
    if scoped.text.is_empty() {
        return vec![];
    }
    let breaks = break_opportunities(scoped.text);
    let segments = soft_break_segments(scoped.text);
    /* Issue #706 — the WHOLE paragraph's levels; the fragment's lines are
    reordered from them. */
    let bidi = paragraph_bidi(&scoped);
    let first_line_index = usize::from(range.start != 0);
    let last_seg = segments.len() - 1;
    let mut lines: Vec<(LineBox, bool)> = vec![];
    for (si, &(lo, hi)) in segments.iter().enumerate() {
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
        let mut seg_lines = compose_width_lines(&scoped, &bidi, &breaks, clo, chi, widths, base);
        if seg_lines.is_empty() {
            seg_lines.push((build_line(&scoped, &bidi, clo, chi), false));
        }
        if let Some(last_line) = seg_lines.last_mut() {
            if chi < hi {
                last_line.1 = true;
            } else if si != last_seg {
                last_line.1 = false;
            }
        }
        lines.extend(seg_lines);
    }
    lines
}

/// L2.1 (#6) — minimum advance assigned to a tab glyph after a
/// non-Left shape-then-place computation lands beyond the next stop.
///
/// Prevents the tab from collapsing to 0 (which would visually overlap
/// the preceding content); the segment then naturally overflows the
/// stop instead. Chosen at 4 px to match Word's observable minimum tab
/// width on a 12-pt body.
const MIN_TAB_FILL_PX: f32 = 4.0;

// Audit gap A.M3 / L2.1 (#6) / RTL fix (issue #20, Left-tab) — geometric
// tab-stop advance.
//
// Tab stops are resolved in LOGICAL (reading) order, which is the only frame
// in which a stop position is meaningful: a stop at `p` means "the content
// that logically FOLLOWS the tab begins at distance `p` from the paragraph's
// leading edge." For an LTR paragraph logical order equals visual
// (physical-left-to-right) order, so a naive visual-order pen walk happened
// to be correct. For an RTL paragraph the per-line BiDi reorder makes the
// content sitting visually-BEFORE a tab the content that logically FOLLOWS
// it; a visual-order pen therefore measured the wrong baseline and the Left
// advance ballooned past the content width, ejecting the leading run off the
// physical-left page edge (the "RTL tab explosion").
//
// This pass builds a logical-order index of every glyph (sorted by absolute
// source cluster — clusters are paragraph-absolute and monotonic with
// reading position, so the sort recovers logical order across BiDi runs) and
// accumulates the pen in that order, starting at `leading_off_px` (the
// leading `<w:start>` indent). When a glyph's source cluster points at a
// U+0009 TAB the advance is rewritten per the matching stop's `TabKind`:
//   * `Left`   — content after the tab starts at the stop.
//   * `Center` — the following segment's midpoint lands at the stop.
//   * `Right`  — the following segment's trailing edge lands at the stop.
//   * `Decimal`— the following segment's first `.`/`,` lands at the stop
//                (falls back to `Right` when the segment has no separator).
// The "following segment" is measured by walking forward in LOGICAL order to
// the next tab (or end of line). The renderer then lays the glyphs out in
// visual order and the alignment offset is applied; because the advance was
// computed against the logical pen, the logically-following run's leading
// edge lands at the stop in BOTH directions (proof in the pen-base comment
// of `layout_paragraph`).
//
// `line.width` is the post-adjustment extent (sum of every glyph advance,
// which equals `pen − leading_off_px`) so downstream justify / alignment
// math operates on visual width.
//
// Interior-anchor directional mirror (issue #20): the alignment anchor of a
// Center / Right / Decimal tab is measured along the segment's READING axis
// from its leading edge, then placed via the same telescoping identity the
// Left tab uses. For a Decimal tab the separator is an INTERIOR point of the
// following segment, so its offset is measured in VISUAL order and mirrored
// for RTL (`compute_tab_advance`) — without that the `.` of an LTR number
// embedded in RTL text landed ~1 glyph-width short of the stop. `base_dir`
// is the paragraph base direction (threaded from `cfg.base_direction`).
#[cfg(test)]
fn apply_tab_advances(
    line: &mut LineBox,
    para_text: &str,
    tab_stops_px: &[TabStopPx],
    leading_off_px: f32,
    base_dir: ShapingDirection,
) {
    let none = PTabFrame {
        objects: &[],
        margin_end: 0.0,
        indent_start: 0.0,
        indent_end: 0.0,
    };
    apply_tab_advances_in(
        line,
        para_text,
        tab_stops_px,
        leading_off_px,
        base_dir,
        none,
    );
}

/// [`apply_tab_advances`] (the doc comment above) with the paragraph's
/// positional tabs (issue #357) resolved against `ptab`.
fn apply_tab_advances_in(
    line: &mut LineBox,
    para_text: &str,
    tab_stops_px: &[TabStopPx],
    leading_off_px: f32,
    base_dir: ShapingDirection,
    ptab: PTabFrame<'_>,
) {
    /* Issue #357 — the positional tabs of the paragraph, by anchor. */
    let mut ptabs: Vec<usize> = ptab
        .objects
        .iter()
        .filter(|o| matches!(o.kind, InlineObjectInfoKind::PositionalTab { .. }))
        .map(|o| o.at as usize)
        .collect();
    if !para_text.contains('\u{0009}') && ptabs.is_empty() {
        line.width = line_advance(&line.runs);
        return;
    }
    ptabs.sort_unstable();
    let bytes = para_text.as_bytes();
    let is_tab = |abs_cluster: usize| bytes.get(abs_cluster).copied() == Some(b'\t');

    /* Logical-order index of every glyph: `(run, glyph, absolute source
    cluster byte)`, sorted ascending by the absolute cluster. The sort is
    stable, so ligature glyphs that share a cluster keep their intra-run
    (visual) order — only the cross-direction reordering is undone. */
    let mut order: Vec<(usize, usize, usize)> = line
        .runs
        .iter()
        .enumerate()
        .flat_map(|(ri, run)| {
            let base = run.source_range.start as usize;
            run.glyphs
                .iter()
                .enumerate()
                .map(move |(gi, g)| (ri, gi, base + g.cluster as usize))
        })
        .collect();
    order.sort_by_key(|&(_, _, c)| c);

    let ctx = TabCtx {
        order: &order,
        bytes,
        base_dir,
        ptabs: &ptabs,
    };
    let mut pen = leading_off_px;
    for (k, &(ri, gi, abs)) in order.iter().enumerate() {
        let positional = ptabs.binary_search(&abs).is_ok() && line.runs[ri].glyphs[gi].id == 0;
        if is_tab(abs) {
            let (stop_pos, stop_kind, leader) = next_tab_stop_after(pen, tab_stops_px);
            let advance = compute_tab_advance(pen, stop_pos, stop_kind, line, k, &ctx);
            line.runs[ri].glyphs[gi].x_advance = advance;
            line.runs[ri].glyphs[gi].leader = leader;
            pen += advance;
        } else if positional && let Some((stop_pos, stop_kind, leader)) = ptab.stop(abs) {
            /* Issue #357 — a positional tab: the stop is fixed by the
            margins / indents, the alignment by the element. */
            let advance = compute_tab_advance(pen, stop_pos, stop_kind, line, k, &ctx);
            line.runs[ri].glyphs[gi].x_advance = advance;
            line.runs[ri].glyphs[gi].leader = leader;
            pen += advance;
        } else {
            pen += line.runs[ri].glyphs[gi].x_advance;
        }
    }
    line.width = (pen - leading_off_px).max(0.0);
}

/// Issue #357 — what a positional tab (`<w:ptab>`) aligns against, in the
/// tab pen's frame (0 = the leading margin, the pen starts at the leading
/// indent): the paragraph's inline objects (the tabs themselves) and its
/// edges.
#[derive(Clone, Copy)]
struct PTabFrame<'a> {
    objects: &'a [InlineObjectInfo],
    /// The trailing margin — the full width the paragraph is laid out in.
    margin_end: f32,
    indent_start: f32,
    indent_end: f32,
}

impl<'a> PTabFrame<'a> {
    fn of(cfg: &'a ParagraphConfig<'a>) -> Self {
        PTabFrame {
            objects: cfg.inline_objects,
            margin_end: cfg.max_width,
            indent_start: cfg.indent_start_px,
            indent_end: cfg.indent_end_px,
        }
    }

    /// The stop of the positional tab anchored at `abs`: `left` / `right`
    /// are the leading / trailing edge (logical, so an RTL paragraph
    /// mirrors them), `center` their midpoint; between the margins or the
    /// indents (`w:relativeTo`).
    fn stop(&self, abs: usize) -> Option<TabStopPx> {
        use engine::run_content::{PTabAlignment, PTabLeader, PTabRelativeTo};
        let info = positional_tab_at(self.objects, abs)?;
        let InlineObjectInfoKind::PositionalTab {
            alignment,
            relative_to,
            leader,
        } = &info.kind
        else {
            return None;
        };
        let (lo, hi) = match relative_to {
            PTabRelativeTo::Margin => (0.0, self.margin_end),
            PTabRelativeTo::Indent => (self.indent_start, self.margin_end - self.indent_end),
        };
        let (pos, kind) = match alignment {
            PTabAlignment::Left => (lo, TabKind::Left),
            PTabAlignment::Center => ((lo + hi) / 2.0, TabKind::Center),
            PTabAlignment::Right => (hi, TabKind::Right),
        };
        let leader = match leader {
            PTabLeader::None => None,
            PTabLeader::Dot => Some(TabLeaderKind::Dot),
            PTabLeader::Hyphen => Some(TabLeaderKind::Hyphen),
            PTabLeader::Underscore => Some(TabLeaderKind::Underscore),
            PTabLeader::MiddleDot => Some(TabLeaderKind::MiddleDot),
        };
        Some((pos, kind, leader))
    }
}

/// Read-only context threaded into [`compute_tab_advance`]: the logical-order
/// glyph index, the paragraph byte buffer, and the base direction. Bundled so
/// the helper stays within the argument-count lint while the (mutable) line
/// is borrowed only per-call.
struct TabCtx<'a> {
    order: &'a [(usize, usize, usize)],
    bytes: &'a [u8],
    base_dir: ShapingDirection,
    /// Issue #357 — positional-tab anchors (sorted): a tab segment ends
    /// at the next one too.
    ptabs: &'a [usize],
}

/// L2.1 (#6) / issue #20 — compute the `x_advance` for the tab glyph at
/// logical index `tab_k` (into `ctx.order`) sitting at logical pen `pen`,
/// targeting `stop_pos` with geometric kind `stop_kind`.
///
/// The non-`Left` kinds align an *anchor* of the logically-following segment
/// (the content from `tab_k + 1` to the next tab, or end of line) to the
/// stop:
///
/// * `Right` — the segment's reading-trailing edge.
/// * `Center` — the segment's midpoint.
/// * `Decimal` — the segment's first `.`/`,` separator (falls back to
///   `Right` when absent).
///
/// **Directional mirror.** The segment's reading-LEADING edge (adjacent to
/// the tab) lands at `box_x = pen + A` (LTR, physical-left) /
/// `max_width − (pen + A)` (RTL, physical-right) — the telescoping identity
/// the Left tab uses. So the advance only needs the anchor's offset *along
/// the reading axis* from that leading edge: `A = stop − pen − anchor_off`.
///
/// `Right` (`segment_advance`) and `Center` (`segment_advance / 2`) offsets
/// are direction-symmetric. The `Decimal` separator is an INTERIOR point, so
/// its offset is measured in VISUAL order (`visual_pre` = advances of segment
/// glyphs visually-left of the `.`) and mirrored for RTL: the reading-leading
/// edge is the physical-RIGHT, so the offset is the complement
/// `segment_advance − visual_pre`. The pre-fix code used the LOGICAL pre-`.`
/// advance, which equals `visual_pre` only when the number runs in the base
/// direction — an LTR number embedded in RTL drifted by the post-`.` span.
///
/// `ctx.order` is the `(run, glyph, absolute cluster)` reading-order index
/// built by [`apply_tab_advances`]; `line.runs` is in VISUAL order, so a
/// glyph's `(run, glyph)` locator compares lexicographically as its visual
/// position.
fn compute_tab_advance(
    pen: f32,
    stop_pos: f32,
    stop_kind: TabKind,
    line: &LineBox,
    tab_k: usize,
    ctx: &TabCtx<'_>,
) -> f32 {
    if matches!(stop_kind, TabKind::Left) {
        return (stop_pos - pen).max(MIN_TAB_FILL_PX);
    }

    let want_decimal = matches!(stop_kind, TabKind::Decimal);
    let mut segment_advance = 0.0_f32;
    /* Visual locators + advances of the following segment's glyphs (only
    collected when needed — Decimal — to find the `.`'s visual offset). */
    let mut seg: Vec<(usize, usize, f32)> = Vec::new();
    let mut dot: Option<(usize, usize)> = None;
    /* Walk forward in LOGICAL order from the glyph after this tab, until the
    next tab (exclusive) or end of line. Using `order` (not the raw run/glyph
    nesting) is what makes multi-tab RTL / mixed-bidi lines measure the
    correct logical segment — the visually-next tab is the logically-PREVIOUS
    one in RTL. */
    for &(ri, gi, abs) in &ctx.order[tab_k + 1..] {
        if ctx.bytes.get(abs).copied() == Some(b'\t') || ctx.ptabs.binary_search(&abs).is_ok() {
            break;
        }
        let adv = line.runs[ri].glyphs[gi].x_advance;
        if want_decimal {
            if dot.is_none() {
                let ch = ctx.bytes.get(abs).copied();
                if ch == Some(b'.') || ch == Some(b',') {
                    dot = Some((ri, gi));
                }
            }
            seg.push((ri, gi, adv));
        }
        segment_advance += adv;
    }

    let rtl = matches!(ctx.base_dir, ShapingDirection::Rtl);
    /* Offset of the alignment anchor from the segment's reading-leading edge. */
    let anchor_off = match stop_kind {
        TabKind::Left => 0.0, // unreachable — early return above.
        TabKind::Right => segment_advance,
        TabKind::Center => segment_advance / 2.0,
        TabKind::Decimal => match dot {
            Some(dloc) => {
                let visual_pre: f32 = seg
                    .iter()
                    .filter(|&&(ri, gi, _)| (ri, gi) < dloc)
                    .map(|&(_, _, adv)| adv)
                    .sum();
                if rtl {
                    segment_advance - visual_pre
                } else {
                    visual_pre
                }
            }
            /* No separator → Word's documented fallback to Right semantics. */
            None => segment_advance,
        },
    };

    (stop_pos - pen - anchor_off).max(MIN_TAB_FILL_PX)
}

/// Audit gap A.M3 / L2.1 (#6) — choose the next tab stop strictly past
/// `pen_x`. Custom stops win when one fits; otherwise the default
/// half-inch grid (`DEFAULT_TAB_GRID_PT`) ceiling-rounded. Grid stops
/// are always `Left` — Word does not allow kind overrides on default-
/// grid stops.
fn next_tab_stop_after(pen_x: f32, custom: &[TabStopPx]) -> TabStopPx {
    let custom_next = custom
        .iter()
        .copied()
        .filter(|&(p, _, _)| p > pen_x + 0.001)
        .min_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    if let Some(stop) = custom_next {
        return stop;
    }
    /* Grid fallback. `(pen / grid).floor() + 1` jumps to the next
    multiple of the grid step regardless of how close pen is. */
    let grid = DEFAULT_TAB_GRID_PT;
    (((pen_x / grid).floor() + 1.0) * grid, TabKind::Left, None)
}

/// Compute one line's `(ascent, descent)` — the line box's height split at
/// the baseline. The configured `line_height` is the author's target
/// (the `<w:spacing w:line>`-equivalent at the engine boundary, matching
/// Word's `lineRule="auto"`): the line box matches it, with the baseline
/// placed so font ascender / descender fit inside.
///
/// Naskh fonts (Amiri, Noto Naskh) ship intrinsic ascent + descent of
/// 2-3× the em size to leave room for tashkeel + verse marks. Before the
/// original fix the layer used the raw font metrics directly — a 24 pt
/// Amiri paragraph rendered at ~70 CSS px per line instead of the
/// configured 36 pt, blowing the page out vertically.
///
/// Policy (mirrors Word's default Auto rule, with a floor for huge runs):
/// - The line box is **at least** `line_height` tall, with baseline at
///   `0.82 × line_height` from the top when font metrics fit inside.
/// - When a run's resolved font envelope (`max ascent + max descent`)
///   exceeds `line_height` — e.g. a 300 pt font in a 36 pt paragraph
///   — the line **expands to fit the envelope** instead of clipping
///   into the top margin or overlapping the next line. The baseline
///   sits at the run's max ascent so the glyph never crosses the line's
///   top edge.
/// - If `line_height` is zero (defensive), fall back to font metrics.
/// - Phase 7 inline images grow the line above `line_height` when an
///   image's height exceeds the box.
///
/// Closes Issue #22 symptoms (1) and (2): top-padding clip + overlapping
/// line wrap on massive `font_size`.
fn line_extents(
    line: &LineBox,
    fonts: &FontStack,
    line_height: f32,
    exact: bool,
    font_line: Option<&FontLinePitch>,
    last: bool,
) -> (f32, f32) {
    if let Some(pitch) = font_line
        && !exact
    {
        return font_line_extents(line, fonts, pitch, last);
    }
    let mut font_ascent = 0.0_f32;
    let mut font_descent = 0.0_f32;
    let mut inline_image_h = 0.0_f32;
    for run in &line.runs {
        if let Some(face) = fonts.face(&run.font) {
            let m = face.metrics(run.attrs.px_size);
            font_ascent = font_ascent.max(m.ascent);
            font_descent = font_descent.max(m.descent.abs());
        }
        /* Phase 7 — inline images can grow the line beyond `line_height`. */
        for g in &run.glyphs {
            if g.inline_image_rel_id.is_some() {
                inline_image_h = inline_image_h.max(g.inline_object_height);
            }
        }
    }

    /* Defensive fallback: callers pass `cfg.line_height * scale` which is
    always > 0 in production, but if it slipped to 0, use font metrics. */
    if line_height <= 0.0 {
        if font_ascent + font_descent <= 0.0 {
            return (0.0, 0.0);
        }
        return (font_ascent.max(inline_image_h), font_descent);
    }

    /* Issue #22 — the line must accommodate the tallest glyph in any
    of its runs. When `font_ascent + font_descent > line_height` the
    `line_height` target alone clips the glyph into the previous line
    or the top margin. Take the max so the line box grows under massive
    font sizes; small sizes stay on the original Auto path. */
    /* Issue #25 — Word "Exactly" spacing: the line box is precisely
    `line_height` tall; tall glyphs and inline images clip into the band
    instead of growing it. Baseline keeps the 82% rule so text inside
    the band sits consistently. */
    if exact {
        let ascent = line_height * 0.82;
        return (ascent, line_height - ascent);
    }

    let glyph_envelope = font_ascent + font_descent;
    let inline_floor = inline_image_h + line_height * 0.18;
    let total = line_height.max(glyph_envelope).max(inline_floor);

    if glyph_envelope > line_height {
        /* Big glyph — baseline at the run's actual ascent so the top of
        the glyph aligns with the line box top. Descender fills the
        remainder; if the total grew further (inline image floor),
        the slack goes to the descent band. */
        let ascent = font_ascent.max(inline_image_h);
        let descent = (total - ascent).max(font_descent);
        return (ascent, descent);
    }

    /* Small glyph (the original Word Auto path): baseline at 82% of the
    line box height. */
    let ascent = (total * 0.82).max(inline_image_h);
    let descent = total - ascent;
    (ascent, descent)
}

/// Issue #329 — [`line_extents`] under Word's font-derived pitch: the
/// single height is the largest `ascent + line gap` plus the largest
/// `descent` among the line's runs (Word's rule, `text_pipeline::
/// LineMetrics`; a run's [`VisualRun::metrics_font`] stands in for its
/// face), an inline image raising the ascent; a line with no text run
/// takes [`FontLinePitch::empty`]. Issue #463 — the paragraph's `last`
/// line also holds the paragraph mark ([`FontLinePitch::empty`] folded
/// into the maxima, as Word sizes it), and nothing else floors a line:
/// no document default, so 8 pt text gets an 8 pt line. The line is
/// `multiple ×` that, at least [`FontLinePitch::at_least`], and the extra
/// (or missing) space goes ABOVE the text, as in Word: the baseline sits
/// one descent above the line's bottom.
fn font_line_extents(
    line: &LineBox,
    fonts: &FontStack,
    pitch: &FontLinePitch,
    last: bool,
) -> (f32, f32) {
    let mut ascent = 0.0_f32;
    let mut descent = 0.0_f32;
    let mut measured = false;
    let mut inline_image_h = 0.0_f32;
    for run in &line.runs {
        let face = run
            .metrics_font
            .as_deref()
            .and_then(|id| fonts.face(id))
            .or_else(|| fonts.face(&run.font));
        if let Some(face) = face
            && run.glyphs.iter().any(|g| g.inline_image_rel_id.is_none())
        {
            let (a, d) = face.line_metrics().scaled(run.attrs.px_size);
            ascent = ascent.max(a);
            descent = descent.max(d);
            measured = true;
        }
        for g in &run.glyphs {
            if g.inline_image_rel_id.is_some() {
                inline_image_h = inline_image_h.max(g.inline_object_height);
            }
        }
    }
    if !measured {
        (ascent, descent) = pitch.empty;
    } else if last {
        ascent = ascent.max(pitch.empty.0);
        descent = descent.max(pitch.empty.1);
    }
    let ascent = ascent.max(inline_image_h);
    let single = ascent + descent;
    let total = (single * pitch.multiple).max(pitch.at_least).max(0.0);
    let line_ascent = (total - descent).max(0.0);
    (line_ascent, total - line_ascent)
}

/// Greedy line breaking. Returns each line paired with whether it ended at a
/// break opportunity (`true`) rather than the end of the paragraph (`false`) —
/// only opportunity-broken non-final lines are justified.
///
/// Each inter-break segment is measured exactly once and its width accumulated
/// into a running line total — so the greedy walk is O(breaks) per paragraph,
/// not the O(breaks²) of re-measuring every growing prefix. Segment widths
/// sum cleanly because break opportunities fall on spaces, where no ligature,
/// kerning or cursive join crosses the boundary.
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
/// margin by the indent.
#[derive(Debug, Clone, Copy)]
struct LineWidths {
    /// The content width after the start / end indents.
    content: f32,
    first_line_px: f32,
    /// `<w:hanging>` as it applies to the TEXT lines: `0` for a list
    /// paragraph, whose hanging indent is the marker's gutter (issue #50).
    hanging_px: f32,
}

impl LineWidths {
    fn of(cfg: &ParagraphConfig<'_>, content: f32) -> Self {
        /* Issue #50 — a list paragraph's `<w:hanging>` is the MARKER's
        gutter, not a first-text-line outdent: Word renders the marker
        inline at `start − hanging` and tabs the body text to `start`. Our
        marker is a side-car box (`build_marker`), so every text line must
        sit at the start indent — outdenting the first line would slide it
        underneath the marker glyph. Non-list paragraphs keep the classic
        hanging behaviour. */
        let has_marker = cfg.marker_text.as_deref().is_some_and(|t| !t.is_empty());
        LineWidths {
            content,
            first_line_px: cfg.first_line_indent_px,
            hanging_px: if has_marker {
                0.0
            } else {
                cfg.hanging_indent_px
            },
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
}

fn compose_lines(cfg: &ParagraphConfig<'_>, widths: LineWidths) -> Vec<(LineBox, bool)> {
    if cfg.text.is_empty() {
        return vec![];
    }
    let breaks = break_opportunities(cfg.text);
    let segments = soft_break_segments(cfg.text);
    let bidi = paragraph_bidi(cfg);

    /* Fast path — no soft break (the overwhelmingly common case). One hard
    segment spanning the whole text; delegate straight to the width-breaker
    so output stays byte-identical to the pre-soft-break composer and the
    visual-diff goldens hold at 0.000 %. */
    if segments.len() == 1 {
        return compose_width_lines(cfg, &bidi, &breaks, 0, cfg.text.len(), widths, 0);
    }

    /* Each U+2028 LINE SEPARATOR (inserted by Shift+Enter) forces a line
    break WITHOUT splitting the paragraph block. Width-break every hard
    segment independently and concatenate. The separator is excluded from
    every segment's byte range (see `soft_break_segments`), so it never
    shapes to a glyph. The line that ends a non-final segment ended at an
    explicit break, not a width fill — flag it `broke == false` so justify
    leaves it ragged (same treatment as a paragraph's final line). The key
    consequence for indentation: every line a soft break produces lands at
    visual index `i > 0` in `layout_paragraph`, so `first_line_indent`
    applies to the paragraph's absolute first line only. */
    let mut lines: Vec<(LineBox, bool)> = vec![];
    let last_seg = segments.len() - 1;
    for (si, &(lo, hi)) in segments.iter().enumerate() {
        let mut seg_lines = compose_width_lines(cfg, &bidi, &breaks, lo, hi, widths, lines.len());
        if seg_lines.is_empty() {
            /* Empty hard segment (doubled separators, or a soft break at the
            very start / end) — emit a zero-width placeholder line so the
            caret can rest on the blank line. */
            seg_lines.push((build_line(cfg, &bidi, lo, hi), false));
        }
        if si != last_seg {
            if let Some(last_line) = seg_lines.last_mut() {
                last_line.1 = false;
            }
        }
        lines.extend(seg_lines);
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
            /* Issue #357 — `<w:cr/>` (U+000D) is the same line break. */
            LINE_SEP | engine::run_content::CARRIAGE_RETURN => {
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

/// Greedy width-based line breaking over the byte range `[lo, hi)` of
/// `cfg.text`, using the precomputed `breaks` (UAX #14 opportunities over
/// the whole text, filtered to this range). Returns each line paired with
/// whether it ended at a break opportunity (`true`) rather than the end of
/// the range (`false`) — only opportunity-broken non-final lines are
/// justified.
///
/// Each inter-break segment is measured and accumulated into a running
/// line total — so the greedy walk is O(breaks) per range, not the
/// O(breaks²) of re-measuring every growing prefix. Segment widths sum
/// cleanly because break opportunities fall on spaces, where no ligature,
/// kerning or cursive join crosses the boundary.
///
/// Issue #702 — the white space a segment ends with hangs: a segment fits
/// when its INK does ([`segment_fits`]), so spaces never push a word onto
/// the next line and are never force-broken.
///
/// Issue #703 — a line committed while a segment is being placed (an
/// ordinary wrap, a hyphenation, a forced break inside an over-long word)
/// never defers the rest of that segment to the next one: the rest is
/// re-tested on the fresh line at once. Measured together with the next
/// word, it used to overflow as ONE unbreakable piece and the next word
/// was cut mid-word. The range's own end is the last candidate — a range
/// cut by a soft break has no UAX #14 opportunity there (the break comes
/// after the separator), and its last word must wrap at its space too.
///
/// Issue #760 — every line is filled to ITS width, `widths.avail(base +
/// k)` for the range's `k`-th line (`base` = the paragraph-absolute index
/// of the range's first line): the first line of a first-line-indented
/// paragraph is narrower, a hanging one's wider.
fn compose_width_lines(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    breaks: &[usize],
    lo: usize,
    hi: usize,
    widths: LineWidths,
    base: usize,
) -> Vec<(LineBox, bool)> {
    if lo >= hi {
        return vec![];
    }

    let mut lines: Vec<(LineBox, bool)> = vec![];
    /* The width of the line being filled: it changes only when a line is
    committed. */
    let avail = |lines: &Vec<(LineBox, bool)>| widths.avail(base + lines.len());
    let mut start = lo;
    let mut last_fit_end = start;
    /* `line_width` is the accumulated width of `[start..seg_from]` — the run
    of segments already accepted onto the current line. */
    let mut seg_from = start;
    let mut line_width = 0.0_f32;

    /* Bound the opportunities to this hard segment: anything at or before
    its start is behind us; anything past `hi` belongs to a later segment (a
    soft break splits them). */
    let candidates = breaks
        .iter()
        .copied()
        .filter(|&b| b > lo && b < hi)
        .chain(std::iter::once(hi));
    for b in candidates {
        while seg_from < b {
            let width = avail(&lines);
            let seg_width = measure_text(
                cfg.fonts,
                &cfg.text[seg_from..b],
                seg_from as u32,
                cfg.spans,
                cfg.base_direction,
                cfg.inline_objects,
            );
            if segment_fits(cfg, width, line_width, seg_from, b, seg_width) {
                line_width += seg_width;
                seg_from = b;
                /* Issue #335 — a line may END right after a U+00AD only when
                the hyphen it then draws fits too; the text still continues
                past it at its natural (invisible) width. */
                if !ends_at_soft_hyphen(cfg.text, b)
                    || line_width + break_hyphen_advance(cfg, start, b) <= width
                {
                    last_fit_end = b;
                }
                break;
            }
            /* Issue #326 — the overflowing word may hyphenate: the line ends
            inside it with a drawn hyphen and the rest of the word opens the
            next line. */
            if let Some(hy) = cfg.hyphenation
                && let Some(at) = crate::hyphen::auto_hyphen_point(
                    cfg, hy, &lines, start, seg_from, b, line_width, width,
                )
                && at > start
            {
                let mut line = build_line(cfg, bidi, start, at);
                append_break_hyphen(&mut line, cfg.fonts, at, LineHyphen::Auto);
                lines.push((line, true));
                start = at;
                seg_from = at;
                last_fit_end = at;
                line_width = 0.0;
                continue;
            }
            if last_fit_end > start {
                /* Overflow. Commit whatever fit so far. */
                lines.push((broken_line(cfg, bidi, start, last_fit_end), true));
                start = last_fit_end;
                seg_from = start;
                line_width = 0.0;
                continue;
            }
            /* Not even the segment's first piece fits on a fresh line. Force
            a break inside it so the word wraps instead of overflowing the
            page (CSS `overflow-wrap: anywhere`). */
            let force = char_break_fit_width(cfg, bidi, start, b, width);
            lines.push((build_line(cfg, bidi, start, force), true));
            start = force;
            seg_from = force;
            last_fit_end = force;
            line_width = 0.0;
        }
    }

    /* Everything up to `hi` is accepted onto the current line by now. */
    if start < hi {
        lines.push((build_line(cfg, bidi, start, hi), false));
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
fn ink_end(text: &str, from: usize, to: usize) -> usize {
    from + text[from..to].trim_end_matches(is_hanging_space).len()
}

/// Issue #702 — does the segment `[seg_from..b]` (natural width
/// `seg_width`) fit on a line already holding `line_width`? The white space
/// the segment ends with would end the line, where it hangs past the
/// margin: only the segment's INK has to fit. The common case — the whole
/// segment fits — measures nothing more.
fn segment_fits(
    cfg: &ParagraphConfig<'_>,
    max_width: f32,
    line_width: f32,
    seg_from: usize,
    b: usize,
    seg_width: f32,
) -> bool {
    if line_width + seg_width <= max_width {
        return true;
    }
    let ink = ink_end(cfg.text, seg_from, b);
    if ink == b {
        return false;
    }
    if ink == seg_from {
        /* Nothing but white space: the line's ink does not grow. */
        return true;
    }
    let ink_width = measure_text(
        cfg.fonts,
        &cfg.text[seg_from..ink],
        seg_from as u32,
        cfg.spans,
        cfg.base_direction,
        cfg.inline_objects,
    );
    line_width + ink_width <= max_width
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
/// ([`ParagraphBidi::line`]). A `<w:cr/>` (U+000D) is the model's LINE
/// break, exactly like U+2028: it is classified as the white space U+2028
/// is (same byte length, so every offset holds), not as the class-B
/// paragraph separator that would end the embeddings and the W / N rules.
fn paragraph_bidi(cfg: &ParagraphConfig<'_>) -> ParagraphBidi {
    const CR: char = engine::run_content::CARRIAGE_RETURN;
    if cfg.text.contains(CR) {
        ParagraphBidi::new(&cfg.text.replace(CR, " "), cfg.base_direction)
    } else {
        ParagraphBidi::new(cfg.text, cfg.base_direction)
    }
}

/// Issue #335 — [`build_line`] for a line that ended at a break
/// opportunity: one ending right after a U+00AD SOFT HYPHEN draws the
/// synthetic break hyphen ([`crate::hyphen::append_break_hyphen`]).
fn broken_line(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    start: usize,
    end: usize,
) -> LineBox {
    let mut line = build_line(cfg, bidi, start, end);
    if ends_at_soft_hyphen(cfg.text, end) {
        append_break_hyphen(&mut line, cfg.fonts, end, LineHyphen::Soft);
    }
    line
}

/// Largest forced-break position in `[start..hard_end]` whose rendered
/// text fits within `max_width` — the line's own width (issue #760,
/// [`LineWidths`]) or issue #82's line segment.
///
/// Issue #703 — only [`forced_break_stops`] qualify, never an arbitrary
/// character boundary. The widest grapheme prefix that fits is found first
/// (the scan stops at the first one that does not, so an unbroken word of
/// any length costs one line's worth of measuring); the stops are then
/// read off a window shaped a few clusters past it, so a ligature reaching
/// across the candidate is seen whole. When not even the first stop fits,
/// that stop is taken so the composer always makes progress (the piece
/// then overflows the line by itself — better than an infinite loop or a
/// split cluster).
///
/// Issue #767 — a stop at or past the end of the segment's INK (an
/// unbreakable piece wider than the line — an in-line picture, one wide
/// glyph — followed only by white space) takes the whole segment: the
/// white space hangs on the overflowing line (#702) instead of opening
/// the next one.
fn char_break_fit_width(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    start: usize,
    hard_end: usize,
    max_width: f32,
) -> usize {
    let mut fit: Option<usize> = None;
    let mut first: Option<usize> = None;
    let mut overflow_at = hard_end;
    for off in grapheme_boundaries(&cfg.text[start..hard_end]).skip(1) {
        let at = start + off;
        if at >= hard_end {
            break;
        }
        first.get_or_insert(at);
        let w = measure_text(
            cfg.fonts,
            &cfg.text[start..at],
            start as u32,
            cfg.spans,
            cfg.base_direction,
            cfg.inline_objects,
        );
        if w <= max_width {
            fit = Some(at);
        } else {
            overflow_at = at;
            break;
        }
    }
    let lookahead = grapheme_boundaries(&cfg.text[overflow_at..hard_end])
        .skip(1)
        .take(FORCED_BREAK_LOOKAHEAD)
        .last()
        .unwrap_or(0);
    let stops = forced_break_stops(cfg, bidi, start, overflow_at + lookahead);
    let at = fit
        .and_then(|f| stops.iter().rev().find(|&&s| s <= f).copied())
        .or(stops.first().copied())
        .or(first)
        .unwrap_or(hard_end);
    if at >= ink_end(cfg.text, start, hard_end) {
        hard_end
    } else {
        at
    }
}

/// Issue #703 — how many grapheme clusters past the first prefix that
/// does not fit [`char_break_fit_width`] shapes, so a ligature that starts
/// at or before the candidate break is seen whole.
const FORCED_BREAK_LOOKAHEAD: usize = 4;

/// Issue #703 — where a forced break may fall strictly inside
/// `[start..end)`, ascending: a grapheme-cluster boundary
/// ([`grapheme_boundaries`] — never between a base and its marks, inside a
/// ZWJ sequence, a flag, before a variation selector) that also starts a
/// glyph cluster of the range as [`build_line`] shapes it (never inside a
/// ligature glyph) and does not part a lam from the alef after it (the
/// mandatory lam-alef ligature, which a face may draw as two contextual
/// glyphs — Amiri does). A range whose text shaped to no glyph at all (no
/// face resolved) takes the grapheme boundaries alone.
fn forced_break_stops(
    cfg: &ParagraphConfig<'_>,
    bidi: &ParagraphBidi,
    start: usize,
    end: usize,
) -> Vec<usize> {
    let line = build_line(cfg, bidi, start, end);
    let mut clusters: Vec<usize> = line
        .runs
        .iter()
        .flat_map(|r| {
            r.glyphs
                .iter()
                .map(move |g| (r.source_range.start + g.cluster) as usize)
        })
        .collect();
    clusters.sort_unstable();
    clusters.dedup();
    let graphemes: Vec<usize> = grapheme_boundaries(&cfg.text[start..end]).collect();
    graphemes
        .windows(2)
        .map(|w| (start + w[0], start + w[1]))
        .filter(|&(_, b)| b < end)
        .filter(|&(_, b)| clusters.is_empty() || clusters.binary_search(&b).is_ok())
        .filter(|&(prev, b)| {
            /* The grapheme before `b` starts with its base letter. */
            let base = cfg.text[prev..].chars().next();
            let next = cfg.text[b..].chars().next();
            !(base == Some(ARABIC_LAM) && next.is_some_and(|c| ARABIC_ALEFS.contains(&c)))
        })
        .map(|(_, b)| b)
        .collect()
}

/// Issue #703 — U+0644 ARABIC LETTER LAM, and the alefs it forms the
/// mandatory lam-alef ligature with (U+0622 / U+0623 / U+0625 / U+0627).
const ARABIC_LAM: char = '\u{0644}';
const ARABIC_ALEFS: [char; 4] = ['\u{0622}', '\u{0623}', '\u{0625}', '\u{0627}'];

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

/// Cut `stretch` (paragraph byte `abs` onwards) into [`Piece`]s, logical
/// order, at every script-class change, style-span boundary and own-piece
/// object. A piece is a unit of FORMATTING; [`shape_stretch`] decides
/// which pieces share a shaping buffer.
fn plan_pieces<'o>(
    fonts: &FontStack,
    stretch: &str,
    abs: u32,
    spans: &[StyleSpan],
    objects: &'o [InlineObjectInfo],
) -> Vec<Piece<'o>> {
    let mut out = Vec::new();
    for (srange, script, complex) in segment_by_script_class(stretch) {
        let mut cursor = abs + srange.start as u32;
        let seg_end = abs + srange.end as u32;
        while cursor < seg_end {
            let Some(span) = style_at(spans, cursor) else {
                break;
            };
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
/// does not resolve are dropped, as before.
///
/// Issue #790 — a character its piece's face has no glyph for is drawn
/// with a loaded face that has one ([`cover_missing`]): one more round,
/// only for a stretch that needs it.
fn shape_stretch<'f, 'o>(
    fonts: &'f FontStack,
    stretch: &str,
    abs: u32,
    spans: &[StyleSpan],
    objects: &'o [InlineObjectInfo],
    direction: ShapingDirection,
) -> Vec<ShapedPiece<'f, 'o>> {
    let mut pieces = plan_pieces(fonts, stretch, abs, spans, objects);
    let mut resolved: Vec<Option<PieceFace<'f>>> = pieces
        .iter()
        .map(|p| {
            let sf = p.span.face_for(p.complex);
            fonts
                .resolve_detailed(p.script, sf.font_family, sf.bold, sf.italic)
                .map(|r| (r, sf.px_size))
        })
        .collect();
    let mut shaped = shape_pieces(stretch, abs, &pieces, &resolved, direction);
    if let Some((covered, faces)) = cover_missing(fonts, stretch, abs, &pieces, &resolved, &shaped)
    {
        shaped = shape_pieces(stretch, abs, &covered, &faces, direction);
        (pieces, resolved) = (covered, faces);
    }
    pieces
        .into_iter()
        .zip(resolved)
        .zip(shaped)
        .filter_map(|((piece, resolved), shaped)| {
            let (resolved, _) = resolved?;
            match shaped {
                None => (piece.marker.is_some() || piece.symbol.is_some())
                    .then_some(ShapedPiece::Object { piece, resolved }),
                Some((range, _)) if range.is_empty() => None,
                Some((range, glyphs)) => Some(ShapedPiece::Text {
                    piece,
                    resolved,
                    range,
                    glyphs,
                }),
            }
        })
        .collect()
}

/// The face and pixel size a [`Piece`] is shaped with.
type PieceFace<'f> = (text_pipeline::Resolved<'f>, f32);

/// A text piece's glyphs and the bytes they stand for (see
/// [`ShapedPiece::Text`]).
type PieceGlyphs = (std::ops::Range<u32>, Vec<text_pipeline::ShapedGlyph>);

/// Issue #790 — move every character that came out as `.notdef` to a
/// loaded face that has it ([`FontStack::resolve_fallback`]), as Word does:
/// the piece is cut around the character (with its marks) and that part
/// gets the other face. `None` when nothing is missing, or nothing loaded
/// has it — the usual answer, found by looking at the glyph ids alone.
fn cover_missing<'f, 'o>(
    fonts: &'f FontStack,
    stretch: &str,
    abs: u32,
    pieces: &[Piece<'o>],
    resolved: &[Option<PieceFace<'f>>],
    shaped: &[Option<PieceGlyphs>],
) -> Option<(Vec<Piece<'o>>, Vec<Option<PieceFace<'f>>>)> {
    let mut missing: Vec<usize> = shaped
        .iter()
        .flatten()
        .flat_map(|(range, glyphs)| {
            glyphs
                .iter()
                .filter(|g| g.glyph_id == 0)
                .map(move |g| (range.start + g.cluster - abs) as usize)
        })
        .filter(|&at| {
            stretch.get(at..).is_some_and(|rest| {
                /* The glyph names its cluster's first byte; which of the
                cluster's characters is missing is settled below. */
                let mut chars = rest.chars();
                let base = chars.next();
                base.into_iter()
                    .chain(chars.take_while(|&c| text_pipeline::continues_cluster(c)))
                    .any(|c| text_pipeline::needs_glyph(c) && fonts.draws(c))
            })
        })
        .collect();
    if missing.is_empty() {
        return None;
    }
    missing.sort_unstable();
    /* The user-perceived characters they belong to, stretch-relative. */
    let bounds: Vec<usize> = text_pipeline::grapheme_boundaries(stretch).collect();
    let mut clusters: Vec<std::ops::Range<usize>> = missing
        .into_iter()
        .map(|at| {
            let next = bounds.partition_point(|&b| b <= at);
            let start = next.checked_sub(1).map_or(0, |k| bounds[k]);
            start..bounds.get(next).copied().unwrap_or(stretch.len())
        })
        .collect();
    clusters.dedup();

    let mut changed = false;
    let mut out_pieces: Vec<Piece<'o>> = Vec::with_capacity(pieces.len() + 2);
    let mut out_faces: Vec<Option<PieceFace<'f>>> = Vec::with_capacity(pieces.len() + 2);
    for ((piece, own), glyphs) in pieces.iter().zip(resolved).zip(shaped) {
        let mut push = |range: std::ops::Range<u32>, face: Option<PieceFace<'f>>| {
            out_pieces.push(Piece {
                range,
                ..piece.clone()
            });
            out_faces.push(face);
        };
        let mut at = piece.range.start;
        if let (Some(_), Some((own, px_size))) = (glyphs, own) {
            let style = piece.span.face_for(piece.complex);
            /* The characters this piece draws with one other face so far:
            neighbours that fall back to the same face stay one run. */
            let mut open: Option<(std::ops::Range<u32>, text_pipeline::Resolved<'f>)> = None;
            let first = clusters.partition_point(|c| abs + c.end as u32 <= piece.range.start);
            for cluster in &clusters[first..] {
                /* A character painted in two colours lies in two pieces:
                each takes its part of it, in the same face. */
                let start = (abs + cluster.start as u32).max(piece.range.start);
                let end = (abs + cluster.end as u32).min(piece.range.end);
                if start >= piece.range.end {
                    break;
                }
                let Some(face) = fonts
                    .resolve_fallback(
                        &stretch[cluster.clone()],
                        own.face,
                        style.bold,
                        style.italic,
                    )
                    .filter(|face| face.id != own.id)
                else {
                    continue;
                };
                changed = true;
                if let Some((range, last)) = &mut open
                    && range.end == start
                    && last.id == face.id
                {
                    range.end = end;
                    continue;
                }
                if let Some((range, last)) = open.take() {
                    at = range.end;
                    push(range, Some((last, *px_size)));
                }
                if at < start {
                    push(at..start, Some((*own, *px_size)));
                }
                open = Some((start..end, face));
            }
            if let Some((range, last)) = open {
                at = range.end;
                push(range, Some((last, *px_size)));
            }
        }
        if at < piece.range.end || piece.range.is_empty() {
            push(at..piece.range.end, *own);
        }
    }
    changed.then_some((out_pieces, out_faces))
}

/// Shape every text piece ([`shape_stretch`]); `None` for a piece with no
/// face and for an object, which is shaped by its own path.
fn shape_pieces(
    stretch: &str,
    abs: u32,
    pieces: &[Piece<'_>],
    resolved: &[Option<PieceFace<'_>>],
    direction: ShapingDirection,
) -> Vec<Option<PieceGlyphs>> {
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
    let mut shaped: Vec<Option<PieceGlyphs>> = Vec::with_capacity(pieces.len());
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
        shaped.extend(
            shape_group(first.face, stretch, abs, &pieces[i..j], px_size, direction)
                .into_iter()
                .map(Some),
        );
        i = j;
    }
    shaped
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
    let context = text_pipeline::ShapeContext {
        pre: &stretch[..g_start],
        post: &stretch[g_end..],
        mark_clusters: seam_in_grapheme,
    };
    let shaped = text_pipeline::shape_text_in_context(face, &text, direction, px_size, context);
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
fn build_line(
    cfg: &ParagraphConfig<'_>,
    para_bidi: &ParagraphBidi,
    start: usize,
    end: usize,
) -> LineBox {
    let line_text = &cfg.text[start..end];
    let bidi = para_bidi.line(cfg.text, start..end);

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
            let (font_id, face, synth) = (resolved.id, resolved.face, resolved.synthesis);
            /* Issue #329 — a substituted family's line metrics may come
            from the original's metric clone (`FontLinePitch`). */
            let metrics_font = resolved.metrics_id.cloned();
            let marker = piece.marker;
            let piece_range = piece.range.clone();
            if let Some(mapped) = piece.symbol {
                /* Issue #730 — one symbol code of a run in a symbol font
                that is not loaded: the Unicode character it stands for,
                from the face covering it (else the visible stand-in),
                exactly as a `<w:sym>`. */
                let reads_as = mapped.to_string();
                let (sym_id, sym_face, sym_text) =
                    symbol_face(cfg.fonts, &reads_as, (font_id, face));
                runs.push(shape_symbol(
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
                ));
                continue;
            }
            if let Some(info) = marker
                && let InlineObjectInfoKind::NoteMarker { text, anchor } = &info.kind
            {
                runs.push(shape_note_marker(
                    face,
                    font_id.clone(),
                    text,
                    *anchor,
                    brun.direction,
                    span,
                    sf,
                    synth.faux_bold,
                    synth.faux_italic,
                    piece_range,
                ));
                continue;
            }
            if let Some(info) = marker
                && let InlineObjectInfoKind::Symbol { text } = &info.kind
            {
                let (sym_id, sym_face, sym_text) = symbol_face(cfg.fonts, text, (font_id, face));
                runs.push(shape_symbol(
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
                ));
                continue;
            }
            if let Some(info) = marker
                && matches!(info.kind, InlineObjectInfoKind::PositionalTab { .. })
            {
                /* Issue #357 — a positional tab: one glyph that draws
                nothing (id 0 is never painted) and takes its advance
                (and leader) from `apply_tab_advances`. */
                runs.push(VisualRun {
                    glyphs: vec![PositionedGlyph {
                        id: 0,
                        cluster: 0,
                        x_advance: 0.0,
                        y_advance: 0.0,
                        x_offset: 0.0,
                        y_offset: 0.0,
                        synthetic: false,
                        inline_image_rel_id: None,
                        inline_footnote_marker: None,
                        inline_note_anchor: None,
                        inline_object_height: 0.0,
                        inline_picture: None,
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
                        baseline_shift_px: sf.baseline_shift_px,
                    },
                    metrics_font: metrics_font.clone(),
                    reads_as: None,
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
                    let picture_frame = match info.map(|i| &i.kind) {
                        Some(InlineObjectInfoKind::Image { frame, .. }) => frame.map(Box::new),
                        _ => None,
                    };
                    let (image_rel, float) = match info.map(|i| &i.kind) {
                        Some(InlineObjectInfoKind::Image { rel_id, .. }) => {
                            (Some(rel_id.clone()), None)
                        }
                        /* Issue #69 — a floating object's sentinel: the
                        glyph reserves NO width and grows NO line; the
                        payload rides to the paginator, which positions
                        the object against its reference frame. */
                        Some(InlineObjectInfoKind::FloatingImage {
                            rel_id,
                            framing,
                            spec,
                            wrap,
                        }) => (
                            None,
                            Some(Box::new(crate::boxes::FloatGlyph {
                                rel_id: rel_id.clone(),
                                width: info.map_or(0.0, |i| i.width_px),
                                height: info.map_or(0.0, |i| i.height_px),
                                framing: *framing,
                                spec: *spec,
                                wrap: wrap.clone(),
                                text_box: None,
                            })),
                        ),
                        /* Issue #83 — a text box rides the float path;
                        an in-line one also reserves its extent below. */
                        Some(InlineObjectInfoKind::TextBox {
                            spec,
                            wrap,
                            text_box,
                        }) => (
                            None,
                            Some(Box::new(crate::boxes::FloatGlyph {
                                rel_id: String::new(),
                                width: info.map_or(0.0, |i| i.width_px),
                                height: info.map_or(0.0, |i| i.height_px),
                                framing: engine::ImageFraming::default(),
                                spec: *spec,
                                wrap: wrap.clone(),
                                text_box: Some(text_box.clone()),
                            })),
                        ),
                        _ => (None, None),
                    };
                    /* `is_float` ⇒ the glyph reserves nothing; an in-line
                    text box is a float that still reserves its box. */
                    let is_float = info.is_some_and(|i| is_floating(&i.kind));
                    PositionedGlyph {
                        id: g.glyph_id as u16,
                        cluster: cluster_src,
                        x_advance: text_glyph_advance(info, g.x_advance),
                        y_advance: g.y_advance,
                        x_offset: g.x_offset,
                        y_offset: g.y_offset,
                        synthetic: false,
                        inline_image_rel_id: image_rel,
                        inline_footnote_marker: None,
                        inline_note_anchor: None,
                        inline_object_height: if is_float {
                            0.0
                        } else {
                            info.map_or(0.0, |i| i.height_px)
                        },
                        inline_picture: picture_frame,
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
                    baseline_shift_px: sf.baseline_shift_px,
                },
                metrics_font: metrics_font.clone(),
                reads_as: None,
            });
        }
    }

    LineBox {
        width: line_advance(&runs),
        origin: Point::default(),
        baseline: 0.0,
        height: 0.0,
        runs,
        alignment: cfg.alignment,
        /* The line's source offset — load-bearing when the range is empty
        (a soft-break placeholder line) and `runs` carries no byte info. */
        source_start: start as u32,
        segments: Vec::new(),
        segment: 0,
        hyphen: crate::boxes::LineHyphen::None,
    }
}

/// Issue #80 — shape a note marker (`"1"`, `"iv"`, …) into one superscript
/// [`VisualRun`] standing in for its U+FFFC anchor. Every glyph maps to
/// cluster 0 (the sentinel's byte); the first carries the marker metadata
/// and the rest are `synthetic` so caret / hit-test slot emission sees
/// ONE stop for the whole mark (exactly the Kashida rule). An empty
/// marker (custom mark follows) still yields one zero-advance carrier
/// glyph so the paginator can find the anchor.
#[allow(clippy::too_many_arguments)]
fn shape_note_marker(
    face: &text_pipeline::LoadedFont,
    font_id: String,
    text: &str,
    anchor: Option<engine::NoteAnchor>,
    direction: ShapingDirection,
    span: &StyleSpan,
    sf: SpanFace<'_>,
    faux_bold: bool,
    faux_italic: bool,
    source_range: std::ops::Range<u32>,
) -> VisualRun {
    let px_size = (sf.px_size * NOTE_MARK_SCALE).max(1.0);
    let raise = sf.px_size * NOTE_MARK_RAISE;
    let mut glyphs: Vec<PositionedGlyph> = Vec::new();
    if !text.is_empty() {
        /* Digits and letters are direction-neutral; shape them LTR so
        "12" never comes out as "21" inside an RTL run. */
        let shaped = shape_text(face, text, ShapingDirection::Ltr, px_size);
        for g in &shaped.glyphs {
            glyphs.push(PositionedGlyph {
                id: g.glyph_id as u16,
                cluster: 0,
                x_advance: g.x_advance,
                y_advance: g.y_advance,
                x_offset: g.x_offset,
                y_offset: g.y_offset,
                synthetic: !glyphs.is_empty(),
                inline_image_rel_id: None,
                inline_footnote_marker: None,
                inline_note_anchor: None,
                inline_object_height: 0.0,
                inline_picture: None,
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
            inline_image_rel_id: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            inline_picture: None,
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
            px_size,
            color: span.color,
            faux_bold,
            faux_italic,
            underline: span.underline,
            strike: span.strike,
            bg_color: span.bg_color,
            baseline_shift_px: sf.baseline_shift_px + raise,
        },
        metrics_font: None,
        reads_as: None,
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
            inline_image_rel_id: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            inline_picture: None,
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
            inline_image_rel_id: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            inline_picture: None,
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
            baseline_shift_px: sf.baseline_shift_px,
        },
        metrics_font: None,
        reads_as: Some(reads_as),
    }
}

/// Issue #80 — advance a note marker contributes to a line, measured the
/// way [`shape_note_marker`] will shape it.
fn measure_note_marker(face: &text_pipeline::LoadedFont, text: &str, px_size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let px = (px_size * NOTE_MARK_SCALE).max(1.0);
    shape_text(face, text, ShapingDirection::Ltr, px).total_advance
}

/// Sum of every glyph advance across a line's runs.
fn line_advance(runs: &[VisualRun]) -> f32 {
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
fn transform_for_shape(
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
/// paragraph with no gaps, so a miss only happens past the text end.
fn style_at(spans: &[StyleSpan], offset: u32) -> Option<StyleSpan> {
    spans
        .iter()
        .find(|s| offset >= s.start && offset < s.end)
        .cloned()
}

/// Total advance of `text` shaped with per-script fonts and per-span sizes —
/// the greedy probe's width estimate. `abs_start` is `text`'s byte offset in
/// the paragraph. Shapes through [`shape_stretch`], exactly as
/// [`build_line`] does (issue #701: one buffer per stretch that shares face
/// and size, context across the rest), so a fitted candidate measures
/// consistently with the line eventually built.
pub(crate) fn measure_text(
    fonts: &FontStack,
    text: &str,
    abs_start: u32,
    spans: &[StyleSpan],
    direction: ShapingDirection,
    inline_objects: &[InlineObjectInfo],
) -> f32 {
    let mut total = 0.0_f32;
    for unit in shape_stretch(fonts, text, abs_start, spans, inline_objects, direction) {
        match unit {
            /* Issue #80 — a note marker measures what its piece will
            shape. Issue #357 — a symbol measures its Unicode equivalent
            in the face it will draw in; a positional tab measures
            nothing (its advance is resolved on the laid-out line). */
            ShapedPiece::Object { piece, resolved } => {
                let sf = piece.span.face_for(piece.complex);
                /* Issue #730 — a symbol code of an unloaded symbol font
                measures the character it stands for, in the face that
                draws it (`build_line`'s symbol piece). */
                if let Some(mapped) = piece.symbol {
                    let (_, sym_face, sym_text) =
                        symbol_face(fonts, &mapped.to_string(), (resolved.id, resolved.face));
                    total += shape_text(sym_face, &sym_text, ShapingDirection::Ltr, sf.px_size)
                        .total_advance;
                    continue;
                }
                total += match piece.marker.map(|m| &m.kind) {
                    Some(InlineObjectInfoKind::NoteMarker { text: mark, .. }) => {
                        measure_note_marker(resolved.face, mark, sf.px_size)
                    }
                    Some(InlineObjectInfoKind::Symbol { text: sym }) => {
                        let (_, sym_face, sym_text) =
                            symbol_face(fonts, sym, (resolved.id, resolved.face));
                        shape_text(sym_face, &sym_text, ShapingDirection::Ltr, sf.px_size)
                            .total_advance
                    }
                    _ => 0.0,
                };
            }
            /* Issue #767 — every glyph measures the advance `build_line`
            gives it: an in-line picture its reserved width. */
            ShapedPiece::Text { glyphs, range, .. } => {
                total += glyphs
                    .iter()
                    .map(|g| {
                        let object = if inline_objects.is_empty() {
                            None
                        } else {
                            sentinel_object(inline_objects, range.start + g.cluster)
                        };
                        text_glyph_advance(object, g.x_advance)
                    })
                    .sum::<f32>();
            }
        }
    }
    total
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

/// Pick a justify strategy for the line — Kashida for Arabic, spaces for Latin,
/// a weighted split for mixed — and stretch the line to `target_width`.
fn justify_line(line: &mut LineBox, target_width: f32, source_text: &str, fonts: &FontStack) {
    /* Issue #702 — the white space the line ends with hangs past the
    margin: it is neither part of the width to fill nor a stretch target. */
    let (ink_end, hang) = trailing_white_space(line, source_text);
    let extra = target_width - (line.width - hang);
    if extra <= 0.0 {
        return;
    }
    let mut slots = line_glyph_slots(line, source_text);
    slots.retain(|s| {
        let run = &line.runs[s.run];
        ((run.source_range.start + run.glyphs[s.glyph].cluster) as usize) < ink_end
    });
    if slots.is_empty() {
        return;
    }

    let arabic_count = slots.iter().filter(|s| s.arabic).count();
    let mode = if arabic_count == 0 {
        JustifyMode::Space
    } else if arabic_count == slots.len() {
        JustifyMode::Kashida
    } else {
        JustifyMode::Mixed
    };

    match mode {
        JustifyMode::None => {}
        JustifyMode::Space => distribute_to_spaces(line, &slots, extra),
        JustifyMode::Kashida => distribute_to_kashida_points(line, source_text, extra, fonts),
        JustifyMode::Mixed => {
            let space_count = slots
                .iter()
                .filter(|s| !s.arabic && s.ch.is_whitespace())
                .count();
            let arabic_share = if space_count == 0 {
                extra
            } else {
                extra * (arabic_count as f32) / (arabic_count + space_count * 2) as f32
            };
            /* Spaces first: `distribute_to_kashida_points` inserts Tatweel
            glyphs, which would shift the space slots' glyph indices. */
            distribute_to_spaces(line, &slots, extra - arabic_share);
            distribute_to_kashida_points(line, source_text, arabic_share, fonts);
        }
    }

    line.width = line_advance(&line.runs);
}

/// Distribute `extra` width evenly across the line's inter-word spaces.
fn distribute_to_spaces(line: &mut LineBox, slots: &[JustifySlot], extra: f32) {
    let targets: Vec<usize> = slots
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.arabic && s.ch.is_whitespace())
        .map(|(i, _)| i)
        .collect();
    if targets.is_empty() {
        return;
    }
    let per = extra / targets.len() as f32;
    for i in targets {
        let s = &slots[i];
        line.runs[s.run].glyphs[s.glyph].x_advance += per;
    }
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
/// highest-priority stroke — receives an equal share of `extra`.
fn distribute_to_kashida_points(
    line: &mut LineBox,
    source_text: &str,
    extra: f32,
    fonts: &FontStack,
) {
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
        match c.join {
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
        return;
    }
    let per = extra / sites.len() as f32;
    /* Inject the Tatweel ink highest gap first per run — inserting glyphs
    shifts later indices, so earlier gaps must be processed last. */
    sites.sort_unstable();
    sites.dedup();
    for &(run_idx, gap) in sites.iter().rev() {
        inject_kashida(&mut line.runs[run_idx], gap, per, fonts);
    }
}

/// Fill a Kashida elongation of width `extra` at glyph gap `gap` of `run`
/// (between `glyphs[gap - 1]` and `glyphs[gap]`) with real Tatweel
/// (U+0640) ink instead of white space (Backlog #2).
///
/// Tiles `n` natural-width Tatweel glyphs — the count nearest `extra /
/// tatweel advance` — and parks the sub-Tatweel remainder on the glyph
/// before the gap (the first Tatweel at a run's start) so the total
/// elongation width stays exact. Every synthetic glyph copies the cluster
/// of the glyph it stretches (the one before the gap, else the one after
/// it), so it maps to the same source byte and the byte<->glyph map used
/// by hit-testing is preserved. Falls back to a plain advance bump when
/// the font carries no Tatweel glyph.
fn inject_kashida(run: &mut VisualRun, gap: usize, extra: f32, fonts: &FontStack) {
    if run.glyphs.is_empty() {
        return;
    }
    let gap = gap.min(run.glyphs.len());
    let stretched = gap.checked_sub(1);
    let tatweel = fonts.face(&run.font).and_then(|face| {
        let gid = face.glyph_id('\u{0640}')?;
        let adv = face
            .glyph_metrics('\u{0640}', run.attrs.px_size)
            .ok()?
            .advance_width;
        (adv > 0.0).then_some((gid, adv))
    });
    let Some((tw_gid, tw_adv)) = tatweel else {
        /* No Tatweel in the font — keep the Phase 3 white-gap behaviour. */
        run.glyphs[stretched.unwrap_or(0)].x_advance += extra;
        return;
    };
    let n = ((extra / tw_adv).round() as i64).max(1) as usize;
    let remainder = extra - (n as f32) * tw_adv;
    let cluster = run.glyphs[stretched.unwrap_or(gap)].cluster;
    let tatweel_glyph = PositionedGlyph {
        id: tw_gid,
        cluster,
        x_advance: tw_adv,
        y_advance: 0.0,
        x_offset: 0.0,
        y_offset: 0.0,
        synthetic: true,
        inline_image_rel_id: None,
        inline_footnote_marker: None,
        inline_note_anchor: None,
        inline_object_height: 0.0,
        inline_picture: None,
        float: None,
        leader: None,
    };
    for _ in 0..n {
        run.glyphs.insert(gap, tatweel_glyph.clone());
    }
    match stretched {
        Some(i) => run.glyphs[i].x_advance += remainder,
        None => run.glyphs[0].x_advance += remainder,
    }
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

    fn test_glyph(cluster: u32, x_advance: f32) -> PositionedGlyph {
        PositionedGlyph {
            id: 0,
            cluster,
            x_advance,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_image_rel_id: None,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            inline_picture: None,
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
        }
    }

    /// Build a one-run LineBox where each `(cluster_byte, x_advance)`
    /// pair describes one glyph in visual order. `source_range` spans
    /// the entire input text so the cluster lookup in
    /// `apply_tab_advances` resolves against `text`.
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
        }];
        LineBox {
            origin: Point::default(),
            baseline: 0.0,
            height: 0.0,
            width: 0.0,
            runs,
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
        apply_tab_advances(&mut line, "\tA", &stops, 20.0, ShapingDirection::Ltr);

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
        apply_tab_advances(&mut line, "X\tWORD", &stops, 0.0, ShapingDirection::Ltr);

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
        apply_tab_advances(&mut line, "X\tWORD", &stops, 0.0, ShapingDirection::Ltr);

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
        apply_tab_advances(
            &mut plain,
            "X\t12",
            &[(100.0_f32, TabKind::Right, None)],
            0.0,
            ShapingDirection::Ltr,
        );
        apply_tab_advances(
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
        let stops = [(100.0_f32, TabKind::Decimal, None)];
        apply_tab_advances(&mut line, "X\t12.5", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(tab_adv, 70.0, "Decimal: tab fills to stop - decimal_offset");
        let pen_after_tab = 10.0 + tab_adv;
        let decimal_pos = pen_after_tab + 20.0;
        assert_close(decimal_pos, 100.0, "decimal separator at stop");
    }

    #[test]
    fn tab_kind_decimal_falls_back_to_right_when_no_separator() {
        /* text = "X\thello"; no '.' / ',' so Decimal falls back to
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
        let stops = [(100.0_f32, TabKind::Decimal, None)];
        apply_tab_advances(&mut line, "X\thello", &stops, 0.0, ShapingDirection::Ltr);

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
        gives 15 - 10 - 20 = -15. Clamp to MIN_TAB_FILL_PX (4.0). */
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
        apply_tab_advances(&mut line, "X\tWORD", &stops, 0.0, ShapingDirection::Ltr);

        let tab_adv = line.runs[0].glyphs[1].x_advance;
        assert_close(tab_adv, MIN_TAB_FILL_PX, "overflow clamps to min fill");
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
        apply_tab_advances(&mut line, "A\tB", &stops, 0.0, ShapingDirection::Rtl);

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
        apply_tab_advances(&mut line, "A\tBC", &stops, 0.0, ShapingDirection::Rtl);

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
        apply_tab_advances(
            &mut line,
            "س\t3.5",
            &[(stop, TabKind::Decimal, None)],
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
        apply_tab_advances(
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

    /* ---- issues #359 / #104 / #249: complex-script twins ---------- */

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

    fn twin_span(len: u32, whole_span: bool) -> StyleSpan {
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
        }
        .with_cs(crate::boxes::ComplexScriptAttrs {
            px_size: 20.0,
            baseline_shift_px: 0.0,
            bold: true,
            italic: false,
            font_family: None,
            whole_span,
        })
    }

    fn twin_layout(text: &str, whole_span: bool) -> ParagraphBox {
        let fonts = latin_arabic_stack();
        layout_paragraph(ParagraphConfig {
            text,
            fonts: &fonts,
            inline_objects: &[],
            spans: &[twin_span(text.len() as u32, whole_span)],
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
            font_line: None,
            hyphenation: None,
        })
    }

    /// Issues #359 / #104 — one span, two attribute sets: the Latin piece
    /// shapes at the Latin size, the Arabic piece at the complex-script
    /// size with the complex-script weight (faux, no bold face loaded).
    #[test]
    fn complex_script_pieces_take_the_span_twins() {
        let text = "ab 12 \u{0628}\u{0628}";
        let para = twin_layout(text, false);
        let runs: Vec<_> = para.lines.iter().flat_map(|l| l.runs.iter()).collect();
        assert_eq!(runs.len(), 2, "{runs:?}");
        for r in &runs {
            let piece = &text[r.source_range.start as usize..r.source_range.end as usize];
            let cs = piece.contains('\u{0628}');
            assert_eq!(r.attrs.px_size, if cs { 20.0 } else { 10.0 }, "{piece:?}");
            assert_eq!(r.attrs.faux_bold, cs, "{piece:?}");
        }
        /* `whole_span` (`<w:rtl/>` / `<w:cs/>`): every piece takes the
        twins, the Latin letters included. */
        let forced = twin_layout(text, true);
        for r in forced.lines.iter().flat_map(|l| l.runs.iter()) {
            assert_eq!(r.attrs.px_size, 20.0);
            assert!(r.attrs.faux_bold);
        }
        assert!(forced.lines[0].width > para.lines[0].width);
    }

    /// A twin set equal to the Latin set is dropped: the nominal path
    /// carries no `cs` and lays out exactly as before the twins existed.
    #[test]
    fn equal_twins_collapse_to_the_latin_set() {
        let span = twin_span(4, false);
        let same = crate::boxes::ComplexScriptAttrs {
            px_size: span.px_size,
            baseline_shift_px: span.baseline_shift_px,
            bold: span.bold,
            italic: span.italic,
            font_family: span.font_family.clone(),
            whole_span: true,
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
            font_line: None,
            hyphenation: None,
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
            ..twin_span(len, false)
        }
        .with_cs(crate::boxes::ComplexScriptAttrs {
            px_size: px,
            baseline_shift_px: 0.0,
            bold: false,
            italic: false,
            font_family: family.map(str::to_string),
            whole_span: false,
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
            font_line,
            hyphenation: None,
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
    /// it with the extra space above the text (the baseline stays one
    /// descent above the line's bottom); `atLeast` floors it.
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
        assert!(
            (d.baseline - (d.height - descent)).abs() < 1e-3,
            "extra space above"
        );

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
        /* "Simplified Arabic" has no metrics clone: the Naskh face's own. */
        let spans = [family_span(
            text.len() as u32,
            20.0,
            Some("simplified-arabic"),
        )];
        let para = pitch_layout(&fonts, text, &spans, 99.0, Some(SINGLE), 1000.0);
        assert_eq!(para.lines[0].runs[0].metrics_font, None);
        assert!((para.lines[0].height - 20.0 * 1.703).abs() < 1e-2);
    }
}

/// Issue #357 — run-content elements in the composer.
#[cfg(test)]
#[path = "run_content_layout_tests.rs"]
mod run_content_layout_tests;

/* Issue #730 — symbol-font runs and markers in the line composer. */
#[cfg(test)]
#[path = "symbol_font_layout_tests.rs"]
mod symbol_font_layout_tests;

/// Issues #700 / #701 — Kashida junctions and shaping across style seams.
#[cfg(test)]
#[path = "arabic_shaping_tests.rs"]
mod arabic_shaping_tests;
#[cfg(test)]
#[path = "glyph_fallback_tests.rs"]
mod glyph_fallback_tests;
