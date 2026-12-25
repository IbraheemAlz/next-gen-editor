//! Hierarchical layout box model (PHASE_3_RENDER_RTL.md §5).
//!
//! `PageBox` → `ParagraphBox` → `LineBox` → `VisualRun` → `PositionedGlyph`.
//! Every box's `origin` is **relative to its parent container**: a `LineBox`
//! origin is relative to its `ParagraphBox`, a `ParagraphBox` origin relative
//! to the `PageBox` content area (the page rect inset by `margins`). The
//! renderer accumulates origins down the tree to reach absolute positions.
//!
//! Pragmatic subset of §5: the boxes carry only data backed by the current
//! pipeline. §5's `Script`, `ParagraphStyleId`, `JustifyInfo`, and
//! `HeaderFooterBox` wait for the styling / script / header-footer subsystems.

use crate::band_blocks::BandBlocks;
use crate::letter_paint::LetterFx;
use crate::note_separator::NoteSeparator;
use crate::page::Margins;
use std::ops::Range;
use text_pipeline::{Alignment, ShapingDirection};

/// Font identifier — a key into the engine's font map.
pub type FontId = String;

/// A point in a parent-relative coordinate space, in PostScript points.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Point {
    pub x: f32,
    pub y: f32,
}

/// A 2D extent, in PostScript points.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

/// Issue #82 — one available horizontal range of a line band, in
/// paragraph-box-relative px (the same space as `LineBox::origin.x`).
/// A band with no float cutouts has exactly one segment spanning the
/// content box; a float that cuts into the band splits it into the
/// ranges left and right of the object (plus its wrap distances). This is
/// the model that unifies column bounds and float cutouts (and, for the
/// text-frame epic #83, frame cutouts): the line composer fills segments
/// in reading order and never sees the object itself.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineSegment {
    pub x0: f32,
    pub x1: f32,
}

impl LineSegment {
    pub fn width(&self) -> f32 {
        (self.x1 - self.x0).max(0.0)
    }
}

/// Issue #82 — which side(s) of a floating object text may flow on
/// (`<wp:wrapSquare wrapText="…">`, ECMA-376 §20.4.3.7 `ST_WrapText`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WrapSide {
    #[default]
    Both,
    Left,
    Right,
    Largest,
}

/// Issue #82 — the wrap contract a floating object declares, in layout
/// px: the wrap kind (`<wp:wrapNone>` / `Square` / `Tight` / `Through` /
/// `TopAndBottom`), the side rule, the four wrap distances (`distT` /
/// `distB` / `distL` / `distR`, already scaled) and — for tight / through
/// wrap — the `<wp:wrapPolygon>` vertices in Word's 21600-unit shape
/// space (`(21600, 21600)` is the object's bottom-right corner). `None`
/// polygon on a tight / through object falls back to the bounding box
/// and is reported (`DegradeReason::WrapPolygonFallback`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FloatWrap {
    pub kind: engine::WrapKind,
    pub side: WrapSide,
    pub dist_top: f32,
    pub dist_bottom: f32,
    pub dist_left: f32,
    pub dist_right: f32,
    pub polygon: Option<Vec<Point>>,
}

impl FloatWrap {
    /// `true` when this object cuts text at all — every kind except
    /// `WrapKind::None` (behind / in front of text).
    pub fn cuts_text(&self) -> bool {
        !matches!(self.kind, engine::WrapKind::None)
    }
}

/// Per-run text attributes the renderer needs — the data the temporary
/// `render::scene::PaintConfig` used to carry out-of-band.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextAttrs {
    pub px_size: f32,
    /// Straight-alpha RGBA fill colour.
    pub color: [u8; 4],
    /// Render this run with synthetic (faux) bold — set when no real bold
    /// face was available (Backlog #1).
    pub faux_bold: bool,
    /// Render this run with synthetic (faux) italic via a shear transform.
    pub faux_italic: bool,
    /// Underline decoration variant (Backlog #1). `None` suppresses the
    /// stroke; the other variants pick the renderer's pattern.
    pub underline: engine::UnderlineStyle,
    /// Draw a strikethrough stroke through the run (Backlog #1).
    pub strike: bool,
    /// Highlight colour painted behind the run's glyphs (Backlog #1).
    pub bg_color: Option<[u8; 4]>,
    /// Audit gap A.M1 — `<w:vertAlign>` baseline shift in layout pt.
    /// Positive lifts the run above the line baseline (superscript);
    /// negative drops it below (subscript). The renderer subtracts
    /// this from each glyph's pen Y when emitting paint commands.
    /// `0.0` for the baseline (the default — no per-glyph offset).
    pub baseline_shift_px: f32,
    /// Issue #855 — the run's scale and position
    /// ([`SpanFx::x_scale`], [`SpanFx::raise_px`]; the raise is part of
    /// [`Self::baseline_shift_px`] already).
    pub fx: SpanFx,
}

/// A resolved rich-text style span — a paragraph byte range `[start, end)` with
/// its fully-resolved style (paragraph defaults already applied).
/// `layout_paragraph` splits shaping runs at these boundaries.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleSpan {
    pub start: u32,
    pub end: u32,
    pub px_size: f32,
    pub color: [u8; 4],
    /// Requested bold — resolved to a real face or faux synthesis at layout.
    pub bold: bool,
    /// Requested italic — resolved to a real face or faux synthesis.
    pub italic: bool,
    pub underline: engine::UnderlineStyle,
    pub strike: bool,
    pub bg_color: Option<[u8; 4]>,
    /// Resolved font id for an explicit family request; `None` keeps the
    /// per-script default face (Backlog #9). Issue #355 — the Latin slot
    /// (`w:ascii` / `w:hAnsi` + their theme bindings): serves every piece
    /// except complex-script ones, which take [`Self::cs`]'s family.
    pub font_family: Option<String>,
    /// Audit gap A.H3 — uppercase the source bytes of this span before
    /// shaping. Set by `build_style_spans` for `<w:caps>` and `<w:smallCaps>`
    /// spans; the shaper guards against case-changing length deltas
    /// (e.g. German `ß` → "SS") to keep glyph clusters aligned with the
    /// paragraph's source bytes.
    pub caps_transform: bool,
    /// Audit gap A.M1 — `<w:vertAlign>`: the size of the text beside
    /// which these letters are raised, or below zero that beside which they
    /// are lowered; `0.0` on the baseline. How far they stand off it is
    /// their font's (`crate::char_fx::script_shift`, issue #1288), so
    /// [`TextAttrs::baseline_shift_px`] has it. `px_size` is the small size
    /// already ([`crate::script_size`]).
    pub baseline_shift_px: f32,
    /// Another set for the pieces whose characters are complex script
    /// (`text_pipeline::is_complex_script`): what DrawingML text has, a
    /// chart's labels (`<a:cs>`). `None` — all of a document's own text —
    /// when they format like the rest of the span: a run of WordprocessingML
    /// takes ONE of its two sets for all its characters, and which one is the
    /// run's mark (issue #852, `engine::SpanStyle::forces_complex_script`).
    pub cs: Option<ComplexScriptAttrs>,
    /// Issue #857 — what the run does to its text besides its face and
    /// colour. `Default` is an ordinary run.
    pub fx: SpanFx,
}

/// Issues #857 / #855 — see [`StyleSpan::fx`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpanFx {
    /// `<w:vanish/>`: the span's bytes are hidden and never composed
    /// ([`crate::hidden`]).
    pub hidden: bool,
    /// Issue #910 — hidden text that is composed all the same, for a screen
    /// that shows it: a dotted line stands under it. Never in a PDF.
    pub hidden_shown: bool,
    /// Set by [`crate::hidden`] only: hidden bytes were taken out right in
    /// front of this span, so no glyph may stand for text on both sides.
    pub seam: bool,
    /// `<w:spacing>`: the advance added after every character
    /// ([`crate::char_fx`]).
    pub spacing_px: f32,
    /// `<w:w>`: the horizontal scale of the glyphs and their advances.
    pub x_scale: f32,
    /// `<w:position>`: how far the run stands above the baseline; its line
    /// grows by it.
    pub raise_px: f32,
    /// Issue #1288 — the size whose line the run has, where its letters are
    /// smaller than that: raised and lowered ones and small capitals. 0: the
    /// size of its letters.
    pub line_px: f32,
    /// The size of the large letters, where this is a small one of small
    /// capitals: raised together, they stand on one line. 0: it is none.
    pub capital_px: f32,
    /// Issues #852 / #959 — how the run says its text is ordered (`<w:rtl/>`,
    /// [`text_pipeline::ParagraphBidi::of_runs`]). `None`: the span comes from
    /// no run (a chart's label), and UAX #9 orders its text.
    pub order: Option<text_pipeline::RunOrder>,
    /// Issue #1019 — the run names no colour: [`StyleSpan::color`] is the one
    /// that shows on what it stands on, and an overlay's colour goes over it.
    pub automatic: bool,
    /// Issue #912 — the pairs of its letters are not kerned (`<w:kern>`), and
    /// no ligature forms that its script can do without
    /// (`<w14:ligatures>`): see [`crate::char_fx`]. Off for text no document
    /// says anything about.
    pub unkerned: bool,
    pub unjoined: bool,
    /// Issue #1454 — the language its text is in (`<w:lang w:val>`), and that
    /// of text of a complex script (`w:bidi`): a face may have letters for it.
    pub language: Option<text_pipeline::LanguageForms>,
    pub language_cs: Option<text_pipeline::LanguageForms>,
    /// Issue #1189 — set by [`crate::guide`] only: small text stands over the
    /// word the span is in.
    pub guide: Option<crate::guide::GuideRoom>,
    /// What else it asks of its font.
    pub typography: engine::Typography,
    /// Issues #1208 / #912 — what is drawn at its letters.
    pub letters: LetterFx,
}

impl SpanFx {
    /// What of it reaches a picture, a note marker or a symbol: they move
    /// and are hidden with their run and have its lines, but are neither spaced
    /// nor scaled.
    pub(crate) fn only_raised(&self) -> Self {
        Self {
            raise_px: self.raise_px,
            line_px: self.line_px,
            automatic: self.automatic,
            guide: self.guide,
            hidden_shown: self.hidden_shown,
            letters: self.letters,
            ..Self::default()
        }
    }
}

impl Default for SpanFx {
    fn default() -> Self {
        Self {
            hidden: false,
            hidden_shown: false,
            seam: false,
            spacing_px: 0.0,
            x_scale: 1.0,
            raise_px: 0.0,
            line_px: 0.0,
            capital_px: 0.0,
            order: None,
            automatic: false,
            unkerned: false,
            unjoined: false,
            language: None,
            language_cs: None,
            guide: None,
            typography: engine::Typography::default(),
            letters: LetterFx::default(),
        }
    }
}

/// Issues #359 / #104 / #249 — a [`StyleSpan`]'s complex-script attribute
/// set (see [`StyleSpan::cs`]). Sizes are layout px like the span's own.
#[derive(Debug, Clone, PartialEq)]
pub struct ComplexScriptAttrs {
    pub px_size: f32,
    /// See [`StyleSpan::baseline_shift_px`].
    pub baseline_shift_px: f32,
    pub bold: bool,
    pub italic: bool,
    /// Resolved font id; `None` keeps the per-script default face.
    pub font_family: Option<String>,
}

/// The attributes one shaped piece of a [`StyleSpan`] uses — the Latin set
/// or the complex-script twins ([`StyleSpan::face_for`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpanFace<'a> {
    pub px_size: f32,
    pub baseline_shift_px: f32,
    pub bold: bool,
    pub italic: bool,
    pub font_family: Option<&'a str>,
}

impl StyleSpan {
    /// Issues #359 / #104 / #249 — attach `cs` as this span's
    /// complex-script set, or clear it when it formats exactly like the
    /// Latin set (then [`Self::face_for`] answers the same either way, and
    /// the nominal path carries no twin).
    pub fn with_cs(mut self, cs: ComplexScriptAttrs) -> StyleSpan {
        let same = cs.px_size == self.px_size
            && cs.baseline_shift_px == self.baseline_shift_px
            && cs.bold == self.bold
            && cs.italic == self.italic
            && cs.font_family == self.font_family;
        self.cs = (!same).then_some(cs);
        self
    }

    /// The attribute set a piece of this span shapes with: [`Self::cs`] when
    /// the span has one and the piece's characters are complex script
    /// (`complex`).
    pub fn face_for(&self, complex: bool) -> SpanFace<'_> {
        match &self.cs {
            Some(cs) if complex => SpanFace {
                px_size: cs.px_size,
                baseline_shift_px: cs.baseline_shift_px,
                bold: cs.bold,
                italic: cs.italic,
                font_family: cs.font_family.as_deref(),
            },
            _ => SpanFace {
                px_size: self.px_size,
                baseline_shift_px: self.baseline_shift_px,
                bold: self.bold,
                italic: self.italic,
                font_family: self.font_family.as_deref(),
            },
        }
    }
}

/// One shaped glyph, positioned by advance/offset relative to the pen. There is
/// no stored absolute x: it is the run pen plus the cumulative `x_advance` of
/// the prior glyphs in the run.
///
/// Phase 7 dropped `Copy`: inline-image glyphs carry the image's media key as
/// a `String`, which is not `Copy`. Callers that previously moved the glyph by
/// value now clone; the storage layout is unchanged.
#[derive(Debug, Clone, PartialEq)]
pub struct PositionedGlyph {
    pub id: u16,
    /// Byte offset into the owning [`VisualRun::source_range`].
    pub cluster: u32,
    pub x_advance: f32,
    pub y_advance: f32,
    /// Where the glyph is drawn, from the pen and up from the baseline; of an
    /// object in the line of text, where the lower left corner of its unturned
    /// frame stands in the room the line keeps for it (issue #1276).
    pub x_offset: f32,
    pub y_offset: f32,
    /// A synthetic glyph layout inserted — a Kashida Tatweel (U+0640). Drawn
    /// like any glyph, but skipped by caret / hit-test slot emission so the
    /// byte<->glyph map is not corrupted (Backlog #2).
    pub synthetic: bool,
    /// Phase 7 / issue #856 — when set, this glyph anchors an in-line
    /// picture or drawing: the renderer paints it at
    /// [`Self::picture_frame_at`]. The text glyph itself is **not** drawn.
    pub inline_picture: Option<crate::InlinePicture>,
    /// Phase 8a / issue #80 — when set, this glyph is the FIRST glyph of
    /// a note marker (`"1"`, `"iv"`, …): the marker text itself. The
    /// marker's digits are shaped into real glyphs at layout time (this
    /// glyph plus `synthetic` continuation glyphs sharing its cluster), so
    /// the renderer paints them like any run; the field is metadata for
    /// the paginator and hit-testing. Issue #275 — the entry a legacy
    /// drop-down shows is set the same way.
    pub inline_footnote_marker: Option<String>,
    /// Issue #80 — the note this marker REFERENCES (body text only). `None`
    /// on the self-mark heading a note body and on every non-marker glyph.
    /// The paginator reserves the note's band space when the line carrying
    /// this glyph is placed.
    pub inline_note_anchor: Option<engine::NoteAnchor>,
    /// Phase 7 — how much height the line keeps for the anchored inline
    /// object, in layout pixels, as `x_advance` is the width it keeps. Folded
    /// into the line's ascent so the line grows to host the image without
    /// clipping. Issue #1276 — with what the object takes past its box; the
    /// object itself is [`Self::picture_frame_at`].
    pub inline_object_height: f32,
    /// Issue #69 — when set, this glyph is the U+FFFC sentinel of a
    /// FLOATING object (`<wp:anchor>`). The glyph itself reserves no
    /// width (`x_advance == 0`) and does not grow the line; the page
    /// assembler resolves the object's rectangle from the spec against
    /// the page / column / paragraph / line the glyph lands on
    /// (`crate::floats::resolve_page_floats`). Boxed — floats are rare
    /// and glyphs are cloned by the million.
    pub float: Option<Box<FloatGlyph>>,
    /// Issue #81 — `Some` on a TAB glyph whose stop carries a
    /// `<w:tab w:leader>`: the renderer fills the tab's advance with the
    /// leader pattern (TOC dot leaders). Geometry-neutral — the
    /// advance is the tab's own, so fingerprints never see it.
    pub leader: Option<TabFill>,
}

impl PositionedGlyph {
    /// A glyph that draws nothing and takes no room: what an object without
    /// ink of its own hangs on.
    pub fn placeholder() -> Self {
        Self {
            id: 0,
            cluster: 0,
            x_advance: 0.0,
            y_advance: 0.0,
            x_offset: 0.0,
            y_offset: 0.0,
            synthetic: false,
            inline_footnote_marker: None,
            inline_note_anchor: None,
            inline_object_height: 0.0,
            inline_picture: None,
            float: None,
            leader: None,
        }
    }
}

/// Issue #191 — the frame of a cropped, turned or mirrored inline picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureFrame {
    /// The UNROTATED frame in layout px (the model's extent).
    pub size: Size,
    pub framing: engine::ImageFraming,
}

impl PositionedGlyph {
    /// `true` for an object that stands in the line of text: a picture, a
    /// drawing, a text box in line with the text (issue #83).
    pub fn is_object_in_line(&self) -> bool {
        let boxed = |f: &FloatGlyph| f.text_box.as_ref().is_some_and(|t| t.inline);
        self.inline_picture.is_some() || self.float.as_deref().is_some_and(boxed)
    }

    /// The size of the picture or drawing in the line, as if it were not
    /// turned.
    pub fn picture_size(&self) -> Size {
        match &self.inline_picture {
            Some(crate::InlinePicture::Framed(p)) => p.frame.size,
            Some(crate::InlinePicture::Drawing(d)) => d.size,
            _ => Size {
                width: self.x_advance,
                height: self.inline_object_height,
            },
        }
    }

    /// Issue #191 — an inline picture as the painters, the hit-test and the
    /// PDF place it: the top-left and size of its UNROTATED frame, given the
    /// pen and the line's baseline, and its framing. Where in the room of the
    /// glyph the frame stands is the glyph's offset; the painter turns it
    /// about its middle.
    pub fn picture_frame_at(
        &self,
        pen_x: f32,
        baseline: f32,
    ) -> (Point, Size, engine::ImageFraming) {
        let size = self.picture_size();
        let framing = self.inline_picture.as_ref().map(|p| p.framing());
        (
            Point {
                x: pen_x + self.x_offset,
                y: baseline - self.y_offset - size.height,
            },
            size,
            framing.unwrap_or_default(),
        )
    }
}

/// Issue #81 — the fill a leadered tab paints across its advance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TabLeaderKind {
    Dot,
    Hyphen,
    Underscore,
    Heavy,
    MiddleDot,
}

impl TabLeaderKind {
    /// The character Word repeats across the tab. None for the two that both
    /// painters draw as shapes.
    pub fn sign(self) -> Option<char> {
        match self {
            Self::Dot => Some('.'),
            Self::Hyphen => Some('-'),
            Self::Underscore => Some('_'),
            Self::Heavy | Self::MiddleDot => None,
        }
    }
}

/// The leader of a laid out tab: what fills it and, issue #1488, how far one
/// sign stands from the next. The PDF shows the signs of the tab's own font,
/// one behind the other; the page draws dots, as many as these.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TabFill {
    pub kind: TabLeaderKind,
    /// The advance of the sign in 256ths of an em, 0 where the font has none.
    /// A byte, which every glyph has to spare.
    em256: u8,
}

impl TabFill {
    pub fn new(kind: TabLeaderKind, font: Option<&text_pipeline::LoadedFont>) -> Self {
        let advance = kind.sign().zip(font).and_then(|(sign, font)| {
            let wide = font.glyph_metrics(sign, 256.0).ok()?;
            Some(wide.advance_width.round().clamp(0.0, 255.0) as u8)
        });
        Self {
            kind,
            em256: advance.unwrap_or(0),
        }
    }

    /// From one sign to the next in text of `px`, where the font says it.
    pub fn pitch(self, px: f64) -> Option<f64> {
        (self.em256 > 0).then(|| px * f64::from(self.em256) / 256.0)
    }
}

/// Issue #69 — the floating-object payload a sentinel glyph carries into
/// pagination. Sizes are layout px (already scaled); the positioning
/// spec is frame-relative and resolved once the anchor's page is known.
/// Issue #83 — the text box a float sentinel carries: the story (shared,
/// laid out after pagination into [`TextBoxFrame::blocks`] at the box's
/// inner width), the shape's paint + inset geometry in layout px, and a
/// content `key` (a hash of the story + shape) that stands in for the
/// story in equality — two glyphs with equal keys paint the same box.
#[derive(Debug, Clone)]
pub struct TextBoxGlyph {
    pub story: std::sync::Arc<engine::TextBoxStory>,
    pub key: u64,
    /// `[left, top, right, bottom]` insets in layout px.
    pub insets: [f32; 4],
    pub v_align: engine::TextBoxVAlign,
    pub fill: Option<[u8; 4]>,
    /// Outline colour + stroke width (layout px).
    pub outline: Option<([u8; 4], f32)>,
    /// `true` for a `<wp:inline>` text box: the sentinel reserves the
    /// box's width and grows the line, and the box paints at the glyph.
    pub inline: bool,
    /// Issue #278 — the note references inside the story (nested boxes
    /// and story tables included), in story order, with the display
    /// marker each was shaped with. The story is laid out only after
    /// pagination, so the paginator reserves these notes' band space on
    /// the line carrying the SENTINEL — a box's notes land on the page
    /// its anchor paragraph lands on. Empty for every story without a
    /// reference (the nominal path).
    pub note_anchors: Vec<(engine::NoteAnchor, String)>,
    /// Issue #856 — the colour the shape's style gives text that names none.
    pub text_color: Option<[u8; 4]>,
    /// Issue #1019 — the colour the shape is filled with, whoever paints it.
    pub ground: Option<[u8; 4]>,
}

impl PartialEq for TextBoxGlyph {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
            && self.insets == other.insets
            && self.v_align == other.v_align
            && self.fill == other.fill
            && self.outline == other.outline
            && self.inline == other.inline
            && self.note_anchors == other.note_anchors
            && self.text_color == other.text_color
            && self.ground == other.ground
    }
}

/// Issue #83 — a positioned text box: its [`TextBoxGlyph`] plus the laid
/// out story. `blocks` origins are relative to the box's CONTENT rect
/// (the float rect inset by `source.insets`), with the vertical-anchor
/// offset already folded into each block's `origin.y` — the renderer is
/// a pure traversal. Lines past the content rect are clipped at paint.
///
/// Issue #165 / #197 — `floats` are the floats anchored in this box's
/// story — nested text boxes (each carrying its own laid-out frame) and
/// floating pictures — resolved against the content rect as a
/// margin-less pseudo page ([`crate::floats::story_frame_page`]): their
/// `origin`s are relative to this box's CONTENT rect, exactly as
/// `blocks` are. Box recursion is bounded by the engine's text-box
/// nesting cap; empty for every story without a float.
#[derive(Debug, Clone)]
pub struct TextBoxFrame {
    pub source: TextBoxGlyph,
    pub blocks: Vec<LayoutBlock>,
    pub floats: Vec<FloatBox>,
}

impl TextBoxFrame {
    /// Issue #165 — visit this frame's story blocks, then every nested
    /// box's (depth-first, document order). Font collection and the PDF
    /// `/ToUnicode` walk use it so a nested story is never missed.
    pub fn for_each_story_blocks(&self, visit: &mut dyn FnMut(&[LayoutBlock])) {
        visit(&self.blocks);
        for f in &self.floats {
            if let Some(tb) = f.text_box.as_deref() {
                tb.for_each_story_blocks(visit);
            }
        }
    }
}

impl PartialEq for TextBoxFrame {
    /// The laid-out blocks are a pure function of `source` and the box
    /// width, so the source decides equality.
    fn eq(&self, other: &Self) -> bool {
        self.source == other.source
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FloatGlyph {
    /// Archive relationship id of the image blob to paint.
    pub rel_id: String,
    /// Object extent in layout px. Issue #191 — of a picture's UNROTATED
    /// frame.
    pub width: f32,
    pub height: f32,
    /// Issue #191 — a picture's crop, rotation and flips (the default for a
    /// text box).
    pub framing: engine::ImageFraming,
    pub spec: FloatSpec,
    /// Issue #82 — the wrap contract (kind, side, distances, polygon)
    /// the page assembler turns into line cutouts.
    pub wrap: FloatWrap,
    /// Issue #83 — `Some` when the floating object is a text box.
    pub text_box: Option<Box<TextBoxGlyph>>,
    /// Issue #856 — `Some` when the object is a drawing instead of a
    /// picture, or (beside `text_box`) the outline of a text box that is no
    /// plain rectangle.
    pub drawing: Option<std::sync::Arc<crate::DrawingBox>>,
}

/// Issue #69 — one positioning axis of a float in layout units. Mirrors
/// `engine::FloatOffset` with EMUs already converted to px and the
/// percentage already normalised to a `0.0..=1.0` fraction of the frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FloatOffsetPx {
    Px(f32),
    Align(engine::FloatAlign),
    /// Fraction of the reference frame's extent (`0.5` ⇒ 50 %).
    Fraction(f32),
}

/// Issue #69 — resolved-unit twin of `engine::FloatAnchor`: everything
/// the page assembler needs to place the object, nothing the writer
/// needs (wrap XML, docPr) — those stay on the document model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatSpec {
    pub h_frame: engine::HRelativeFrom,
    pub h_offset: FloatOffsetPx,
    pub v_frame: engine::VRelativeFrom,
    pub v_offset: FloatOffsetPx,
    /// `Some((x, y))` ⇒ `simplePos="1"`: page-absolute placement in px
    /// that overrides both axes.
    pub simple_pos: Option<Point>,
    /// `relativeHeight` — z-order among floats (higher paints later).
    pub z_order: u32,
    /// `behindDoc` — paint under the text.
    pub behind_doc: bool,
    /// `hidden` — resolved into a [`FloatBox`] for hit-testing but never
    /// painted.
    pub hidden: bool,
}

/// Issue #69 — which laid-out paragraph on a page owns a float's anchor,
/// so hit-testing can map the float back to an engine block path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FloatAnchorRef {
    /// `page.blocks[block]` (a paragraph, or a table when `cell` is set).
    Body {
        block: usize,
        cell: Option<CellAnchorRef>,
    },
    /// A paragraph inside the page's header band: `band.blocks[block]`,
    /// which is the header part's block `block` (issue #573 — the active
    /// part's floating pictures are addressed story-rooted by it), or one
    /// in a cell of the table that stands there (issue #137).
    Header {
        block: usize,
        cell: Option<CellAnchorRef>,
    },
    /// The same for the page's footer band.
    Footer {
        block: usize,
        cell: Option<CellAnchorRef>,
    },
}

impl FloatAnchorRef {
    /// The block of the page or band the anchor stands in, and the cell when
    /// that is a table.
    pub fn place(&self) -> (usize, Option<&CellAnchorRef>) {
        match self {
            Self::Body { block, cell }
            | Self::Header { block, cell }
            | Self::Footer { block, cell } => (*block, cell.as_ref()),
        }
    }

    /// The number of its paragraph ([`ParagraphBox::source_paragraph_id`]) in
    /// the document; `blocks` are the page's or band's own.
    pub fn paragraph_id(&self, blocks: &[LayoutBlock]) -> Option<u32> {
        let (block, cell) = self.place();
        let (mut found, mut first) = (blocks.get(block)?, 0);
        for step in cell.map_or(&[][..], |c| &c.0) {
            let LayoutBlock::Table(t) = found else {
                return None;
            };
            let row = t.rows.get(step.row)?;
            first += row.first_paragraph;
            found = row.cells.get(step.col)?.content.get(step.inner)?;
        }
        Some(first.saturating_add(found.as_paragraph()?.source_paragraph_id))
    }
}

/// Issue #69 / #1100 — where a float anchored in a table stands: a step for
/// every table around its paragraph, the outermost first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellAnchorRef(pub std::sync::Arc<[CellStep]>);

/// One table's part of a [`CellAnchorRef`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellStep {
    /// `rows[row].cells[col].content[inner]` of the laid-out table.
    pub row: usize,
    pub col: usize,
    pub inner: usize,
    /// The same in the document: `(row, cell, block)`. A table cut by a page
    /// end counts its rows anew, and a cut cell its content.
    pub source: (u32, u32, u32),
}

/// Issue #69 — one positioned floating object on a page. `origin` is
/// **page-relative** (the page's top-left corner, NOT the content area —
/// floats are placed against page / margin / column frames, so the
/// renderer adds only the page top). `frame_origin` is the top-left of
/// the reference frame the object's offsets were measured from, so an
/// interactive drag can convert a new page position back into
/// frame-relative EMU offsets (`Command::MoveImage`).
#[derive(Debug, Clone, PartialEq)]
pub struct FloatBox {
    /// Issue #191 — the top-left and size of the UNROTATED frame; what a
    /// turned picture covers on the page is [`Self::painted_rect`].
    pub origin: Point,
    pub size: Size,
    /// Issue #191 — a picture's crop, rotation and flips (the default for a
    /// text box).
    pub framing: engine::ImageFraming,
    pub rel_id: String,
    /// Sentinel byte offset in the anchor paragraph's source text.
    pub at: u32,
    pub anchor: FloatAnchorRef,
    pub z_order: u32,
    pub behind_doc: bool,
    pub hidden: bool,
    pub frame_origin: Point,
    /// Issue #82 — the wrap contract carried from the sentinel glyph, so
    /// the wrap plan (`crate::wrap::derive_plan`) can register this
    /// object's cutouts against every paragraph it overlaps.
    pub wrap: FloatWrap,
    /// Issue #83 — the text box this float is (`None` for a picture).
    pub text_box: Option<Box<TextBoxFrame>>,
    /// Issue #856 — the drawing to paint at [`Self::origin`] instead of the
    /// picture `rel_id` names; of a text box, the shape under its story.
    pub drawing: Option<std::sync::Arc<crate::DrawingBox>>,
}

/// Issue #1009 — what the floating objects of a page lie on, the lowest first,
/// as Word stacks them whatever a header's object says about the text: the
/// header and the footer whole, their own text between their two layers, then
/// all that is the body's (measured in Word for the web, 2026-12-24).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FloatLayer {
    /// A header's or footer's, behind its text.
    BandBehind,
    /// … in front of it, behind all of the body.
    BandFront,
    /// The body's, behind its text. The objects of a text box count from the
    /// box: they have the body's two layers.
    BodyBehind,
    BodyFront,
}

impl FloatLayer {
    /// The objects of this layer that paint, the lowest first.
    pub fn of(self, floats: &[FloatBox]) -> Vec<&FloatBox> {
        let mut out: Vec<&FloatBox> = floats
            .iter()
            .filter(|f| f.layer() == self && f.paints())
            .collect();
        engine::sort::by_key(&mut out, |f| f.z_order);
        out
    }
}

impl FloatBox {
    pub fn layer(&self) -> FloatLayer {
        match (&self.anchor, self.behind_doc) {
            (FloatAnchorRef::Body { .. }, true) => FloatLayer::BodyBehind,
            (FloatAnchorRef::Body { .. }, false) => FloatLayer::BodyFront,
            (_, true) => FloatLayer::BandBehind,
            (_, false) => FloatLayer::BandFront,
        }
    }

    /// `true` when the object paints. A hidden one is kept for hit-testing
    /// only; a picture or text box of no area has nothing to show, while a
    /// drawing may — a straight line is as flat as its box (issue #856).
    pub fn paints(&self) -> bool {
        let has_area = self.size.width > 0.0 && self.size.height > 0.0;
        !self.hidden && (has_area || (self.drawing.is_some() && self.text_box.is_none()))
    }

    /// Issue #191 — the rect the object covers: the bounding box of a turned
    /// picture's frame (it turns about the frame's centre), the frame itself
    /// for everything upright. Text wraps around it and the footnote band is
    /// kept clear of it.
    pub fn painted_rect(&self) -> (Point, Size) {
        if self.framing.rotation == 0 {
            return (self.origin, self.size);
        }
        let (w, h) = (self.size.width, self.size.height);
        let (bw, bh) = self.framing.bounds(f64::from(w), f64::from(h));
        let (bw, bh) = (bw as f32, bh as f32);
        (
            Point {
                x: self.origin.x + (w - bw) / 2.0,
                y: self.origin.y + (h - bh) / 2.0,
            },
            Size {
                width: bw,
                height: bh,
            },
        )
    }

    /// Issue #83 — page-relative top-left and size of a text box's
    /// content rect (the float rect inset by the shape's insets). `None`
    /// for a picture.
    pub fn text_box_content_rect(&self) -> Option<(Point, Size)> {
        let tb = self.text_box.as_deref()?;
        let [l, t, r, b] = tb.source.insets;
        Some((
            Point {
                x: self.origin.x + l,
                y: self.origin.y + t,
            },
            Size {
                width: (self.size.width - l - r).max(0.0),
                height: (self.size.height - t - b).max(0.0),
            },
        ))
    }
}

/// A maximal run of glyphs sharing one font, direction, and style — the unit
/// produced by BiDi reordering. Glyphs are in visual (left-to-right) order.
#[derive(Debug, Clone, PartialEq)]
pub struct VisualRun {
    pub glyphs: Vec<PositionedGlyph>,
    pub font: FontId,
    pub direction: ShapingDirection,
    /// Byte range in the source paragraph text this run was shaped from.
    pub source_range: Range<u32>,
    pub attrs: TextAttrs,
    /// Issue #329 — whose line metrics (`FontStack::line_metrics`: a face's
    /// id, or a replaced family of published metrics, #474) stand in for
    /// [`Self::font`]'s in a font-derived line pitch
    /// ([`crate::FontLinePitch`]): set when the run's family was substituted
    /// by a face of another line height (Arabic text in a run named Arial
    /// shapes with a Naskh face but takes Arial's — Liberation Sans's — line
    /// height, as Word lays it out with Arial). `None` uses `font`'s own.
    pub metrics_font: Option<FontId>,
    /// Issues #764 / #784 — what the run's glyphs STAND FOR when it is not
    /// the source text at [`Self::source_range`], `None` for every other
    /// run. PDF text extraction reads it (`format-pdf`
    /// `text_map::run_clusters`).
    pub reads_as: Option<ReadsAs>,
    /// Issue #858 — the formula the run is: one glyph that draws nothing and
    /// is as wide as the box, whose own glyphs and rules stand around the
    /// run's baseline.
    pub math: Option<std::sync::Arc<crate::math::MathBox>>,
}

/// What a run's glyphs stand for ([`VisualRun::reads_as`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadsAs {
    /// Issue #764 — a symbol (`<w:sym>`, or one code of a run in a symbol
    /// font no loaded face answers to): it draws this Unicode character while
    /// its source bytes are the private-use code / the U+FFFC anchor, so a
    /// copied bullet is `•`, not `U+F0B7`.
    Symbol(char),
    /// Issue #784 — text that shows a field's value of this page where the
    /// source holds the stored one.
    Live(std::sync::Arc<LiveText>),
}

/// The text a run was laid out from ([`ReadsAs::Live`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveText {
    pub text: String,
    /// Where each glyph's cluster starts in `text`. The run's own clusters
    /// address the source, which has fewer places for a longer value.
    pub clusters: Vec<u32>,
}

/// One laid-out line. `origin` is relative to the parent [`ParagraphBox`];
/// `origin.x` already carries the alignment offset, so the renderer never
/// recomputes alignment.
#[derive(Debug, Clone, PartialEq)]
pub struct LineBox {
    pub origin: Point,
    /// Baseline offset below `origin.y`.
    pub baseline: f32,
    pub height: f32,
    /// The part of [`Self::height`] at the line's bottom that a line spacing
    /// above single adds. Nothing stands in it, and a page may end in it:
    /// what must have room is [`Self::needs`].
    pub spare: f32,
    /// Content width — natural, or the justified target.
    pub width: f32,
    pub runs: crate::LineRuns,
    pub alignment: Alignment,
    /// Source byte offset where this line begins. Normally redundant with
    /// `runs[0].source_range.start`, but load-bearing for EMPTY lines that
    /// carry no runs — a trailing/doubled soft break (`U+2028`) emits a
    /// runless placeholder line, and the caret/hit-test geometry needs its
    /// true source offset to resolve a caret at `offset == text.len()` onto
    /// it (otherwise an empty line reports byte 0 and the caret snaps back
    /// to the paragraph's first line).
    pub source_start: u32,
    /// Issue #82 — the available horizontal ranges of the band this line
    /// sits in, after float cutouts, sorted left → right in
    /// paragraph-box-relative px. **Empty ⇒ the whole content box** — the
    /// pre-#82 shape, which allocates nothing and is what every paragraph
    /// without a nearby float still produces (fingerprints unchanged by
    /// construction). When non-empty, [`Self::segment`] indexes the range
    /// this line's runs were composed into; sibling lines filling the
    /// other ranges of the same band share `origin.y`, `baseline` and
    /// `height` (one band, one baseline).
    pub segments: Vec<LineSegment>,
    /// Issue #82 — index into [`Self::segments`] (0 when `segments` is
    /// empty).
    pub segment: usize,
    /// Issues #335 / #326 — the line broke inside a word and ends with a
    /// drawn hyphen: a `synthetic` glyph at the line's logical end (not
    /// in the source text — caret slots, the accessibility mirror and
    /// text extraction skip it). [`LineHyphen::None`] for every other
    /// line; the geometry fingerprint hashes the flag only when set.
    pub hyphen: LineHyphen,
}

/// Issues #335 / #326 — why a line ends with a drawn hyphen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum LineHyphen {
    /// No hyphen: the line ended at a space, a hard break, the paragraph
    /// end, or a forced character break.
    #[default]
    None,
    /// The line broke right after a U+00AD SOFT HYPHEN
    /// (`<w:softHyphen/>`, an optional hyphen the author placed).
    Soft,
    /// The line broke at an automatic hyphenation point
    /// (`<w:autoHyphenation/>`, issue #326).
    Auto,
}

impl LineHyphen {
    pub fn is_none(self) -> bool {
        self == LineHyphen::None
    }
}

impl LineBox {
    /// Issue #82 — the segment this line was composed into, when the
    /// band was cut by a float. `None` for a full-width line.
    pub fn segment_range(&self) -> Option<LineSegment> {
        self.segments.get(self.segment).copied()
    }

    /// Where the line starts on its baseline, in the box it stands in.
    pub fn foot(&self) -> Point {
        Point {
            x: self.origin.x,
            y: self.origin.y + self.baseline,
        }
    }

    /// What of the line must have room on a page: all of it but the extra
    /// space of its line spacing, which may hang over the end of the page.
    pub fn needs(&self) -> f32 {
        self.height - self.spare
    }
}

/// Phase 2 audit (gap D.1) — complex-field overlay propagated from the
/// source [`engine::Field`] into the laid-out paragraph. `evaluated_text`
/// is `None` until the paginator stamps the per-page value (PAGE /
/// NUMPAGES); other instructions keep `None` and the renderer paints
/// the cached display text already baked into the paragraph's glyphs.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutField {
    /// Byte range `[start, end)` in the source paragraph text that
    /// carries the field's cached display value.
    pub byte_range: Range<u32>,
    /// Field code lifted from the source `<w:instrText>` — kept as the
    /// trimmed source string so re-evaluation rules live in one place
    /// (`engine::Field::keyword` + `evaluate`).
    pub instruction: String,
    /// Issue #782 — the language a DATE / TIME value is written in
    /// (`engine::StyleCascade::field_language`, resolved where the overlay
    /// is built: the paginator knows neither runs nor styles).
    pub language: engine::DateLanguage,
    /// Per-page evaluated string the paginator stamps before flushing.
    /// `None` ⇒ renderer paints the original cached glyphs.
    pub evaluated_text: Option<String>,
}

impl LayoutField {
    /// What the field says under `env`: the names of a date in its own language
    /// (issue #782), a number in that of the text (#1123, `\* Ordinal`).
    /// `None`: nothing `env` knows, the stored result stands.
    pub fn value(&self, env: &engine::FieldEnv) -> Option<String> {
        match self.typed() {
            typed @ (engine::TypedField::Date { .. } | engine::TypedField::Time { .. }) => {
                typed.evaluate_in(&env.with_language(self.language))
            }
            typed => typed.evaluate_in(env),
        }
    }

    /// Whether it says something else on every page.
    pub fn is_of_the_page(&self) -> bool {
        self.typed().is_of_the_page()
    }

    /// The field codes are the model's to read.
    fn typed(&self) -> engine::TypedField {
        let field = engine::Field {
            start: self.byte_range.start,
            end: self.byte_range.end,
            instruction: self.instruction.clone(),
            span: None,
            source: None,
        };
        field.typed()
    }
}

/// One laid-out paragraph. `origin` is relative to the [`PageBox`] content area.
#[derive(Debug, Clone, PartialEq)]
pub struct ParagraphBox {
    pub origin: Point,
    pub size: Size,
    pub lines: Vec<LineBox>,
    pub direction: ShapingDirection,
    /// The number or bullet of a list item, standing on the first line
    /// ([`crate::marker`]). `None` for every other paragraph, and for an item
    /// whose number shows nothing.
    pub marker: Option<MarkerBox>,
    /// Phase 6 — flat index into the per-document source-paragraph text
    /// table the PDF `/ToUnicode` builder consumes. Engine-wasm fills it at
    /// layout time; the paginator preserves it through paragraph splits
    /// (head and tail share the same id, both lookup the same full source
    /// text — glyph clusters are byte offsets into that full text).
    /// `u32::MAX` ⇒ unset (a paragraph no document holds, and older callers).
    pub source_paragraph_id: u32,
    /// Phase 2 audit (gap D.1) — complex-field overlays the paginator
    /// re-evaluates per page. Layout fills this from
    /// [`engine::Paragraph::fields`]; the paginator mutates
    /// `evaluated_text` on the page-owned copy of the `ParagraphBox`.
    pub fields: Vec<LayoutField>,
    /// Phase 2 audit (gap A.12) — line indices after which the
    /// paginator must force `flush_page`. Populated by the layout
    /// builder for every line containing a `\u{000C}` FORM FEED (the
    /// reader's representation of `<w:br w:type="page"/>`). The
    /// paginator's `push_paragraph_split` consults this list before
    /// the budget-based split so a mid-paragraph page break fires
    /// regardless of remaining content height. Indices remap on
    /// paragraph split (head keeps `[i ≤ split_idx]`; tail keeps
    /// `[i > split_idx]` shifted by `split_idx + 1`).
    pub page_break_after_line: Vec<usize>,
    /// Audit gap A.M4 / issue #648 — `<w:pPr><w:pBdr>`: the strokes and
    /// the room they take in this box (`size.height` includes it, and the
    /// lines start [`Self::text_top`] below the box's top). Set through
    /// [`Self::set_borders`]; painted — one box for a run of joined
    /// paragraphs — through [`crate::paragraph_decor`]. `None` ⇒ no
    /// border (the default). Boxed — few paragraphs have borders, and
    /// every laid-out one is moved and cached.
    pub borders: Option<Box<crate::ParagraphBorders>>,
    /// Sprint 6 (UI Edition) — `<w:pPr><w:shd>` paragraph shading.
    /// Painted by [`crate::paragraph_decor`] under the borders: the
    /// border box of a bordered paragraph, else from indent to indent.
    /// `None` ⇒ no shading.
    pub shading: Option<crate::ParagraphFill>,
    /// Issue #880 — the paragraph's `bar` tab stops, in layout units from
    /// its leading margin: a vertical line each over the paragraph's whole
    /// height, painted by [`crate::paragraph_decor`]. Paint-only (not part
    /// of any fingerprint); both halves of a split keep them.
    pub bars: Vec<f32>,
    /// Issue #87 — `<w:keepNext/>`: keep this paragraph's last line on
    /// the same page as the next block's first line. The paginator
    /// honours it as an *optional* constraint: a chain of keep-next
    /// blocks moves to the next page together when the following block
    /// does not fit, and the constraint is released (with a
    /// `KeepChainDropped` note) when the chain is already at a page top
    /// or the watchdog reaches stage (a). A split paragraph's head never
    /// keeps (its keep is with its own tail); the tail inherits the flag.
    /// Engine-wasm sets it from the resolved (style-cascaded)
    /// `engine::ParaProperties::keep_next` (issue #95).
    pub keep_next: bool,
    /// Issues #94 / #95 — the paragraph's pagination properties beyond
    /// keep-with-next: its resolved before / after spacing (so a block
    /// the paginator re-places — a relocated keep-with-next chain —
    /// keeps its gaps) and the keep-lines / widow-control constraints.
    /// `Default` is "no spacing, no constraint", the historical
    /// behaviour of every layout-only paragraph.
    pub flow: ParaFlow,
    /// What tracked changes show beside the text ([`ReviewMarks`]).
    /// Paint-only — it never moves geometry (not part of any fingerprint).
    pub review_mark: Option<Box<ReviewMarks>>,
    /// Issue #1261 — the text the box was laid out from, for the formatting
    /// marks ([`crate::format_marks`]). Paint-only like the above.
    pub source: Option<std::sync::Arc<crate::ParagraphSource>>,
}

/// What a paragraph's tracked changes show beside its own text.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct ReviewMarks {
    /// Issue #262 — the paragraph MARK carries a tracked change (an
    /// inserted / deleted mark), painted as a pilcrow in this colour just
    /// past the end of the last line. A split gives it to the tail, which
    /// owns the mark.
    pub pilcrow: Option<[u8; 4]>,
    /// Issue #47 — the places (bytes of the source text) that changed: a bar
    /// stands beside their lines ([`crate::change_bars`]). An empty one
    /// means the line it is in.
    pub changed: Vec<(u32, u32)>,
}

impl ReviewMarks {
    /// `None` when there is nothing to show.
    pub fn new(pilcrow: Option<[u8; 4]>, changed: Vec<(u32, u32)>) -> Option<Box<Self>> {
        (pilcrow.is_some() || !changed.is_empty()).then(|| Box::new(Self { pilcrow, changed }))
    }

    /// The marks of a paragraph's two parts, the second one from byte `at`
    /// of its text on. Issue #262 — the paragraph mark ends the second.
    pub(crate) fn split_at(self, at: u32) -> (Option<Box<Self>>, Option<Box<Self>>) {
        let before = self.changed.iter().copied().filter(|&(from, _)| from < at);
        let before = Self::new(None, before.collect());
        let after = self.changed.iter().copied();
        let after = after.filter(|&(from, to)| from >= at || to > at);
        (before, Self::new(self.pilcrow, after.collect()))
    }
}

/// Issues #94 / #95 — per-paragraph pagination inputs carried on the
/// [`ParagraphBox`] so they survive a re-push (splits, keep-chain
/// relocation).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ParaFlow {
    /// Resolved `<w:spacing w:before>` in layout units (scale applied).
    /// Stamped by [`crate::paginate::Paginator::push_block`] from its
    /// `before` argument; a split tail carries `0.0` (a continuation
    /// has no gap above it).
    pub space_before: f32,
    /// Resolved `<w:spacing w:after>` in layout units. A split head
    /// carries `0.0` (its tail owns the gap below the paragraph).
    pub space_after: f32,
    /// Issue #842 — the space-before is Word's automatic gap
    /// (`w:beforeAutospacing`), which stands between two paragraphs only:
    /// [`crate::paginate::Paginator::push_block`] gives a block that opens
    /// a page or a column none (a plain space-before stays there).
    pub auto_before: bool,
    /// `<w:keepLines/>` — do not split this paragraph across pages /
    /// columns when it can move to the next one whole.
    pub keep_lines: bool,
    /// `<w:widowControl/>` — a split may not leave a single line on
    /// either side (Word's default is ON; the engine adapter resolves
    /// the default, this box-level flag defaults to off).
    pub widow_control: bool,
    /// Issue #75 — `<w:pageBreakBefore/>`: the paragraph opens a new
    /// page. [`crate::paginate::Paginator::push_block`] flushes the
    /// current page first when it already holds content (Word: no
    /// break at the top of a page, so a paragraph that already starts
    /// a page — a section's first paragraph after a next-page break,
    /// say — never double-breaks). Only the top-level push consults
    /// it: a split tail, a relocated keep-chain block or a table-cell
    /// paragraph never breaks, and the engine adapter only stamps it
    /// on body-story paragraphs (header / footer / note / cell stories
    /// ignore the property, as Word does).
    pub page_break_before: bool,
    /// Issue #1071 — the paragraph is ONE line in every width from this one
    /// on, and nothing but where that line stands depends on the width
    /// ([`ParagraphBox::move_to_width`]).
    pub fits_from: Option<f32>,
    /// Issue #1261 — the last paragraph of a table cell: its end is the
    /// cell's.
    pub ends_cell: bool,
    /// Issue #1360 — how far down its paragraph this part of it begins: the
    /// height of the text on the pages and in the columns in front.
    pub from_row: f32,
    /// Issue #1360 — how it stands to the objects of its page's header and
    /// footer.
    pub bands: BesideBands,
    /// Issue #1226 — an item of a checklist that is ticked: a screen shows it
    /// paler, paper does not. On both sides of a page break.
    pub ticked: bool,
}

/// Issue #1360 — whether a paragraph was laid out around what the header and
/// the footer of its page hold when it was placed there
/// ([`crate::paginate`]'s `beside_bands`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BesideBands {
    /// Nobody asked: the wrap plan says what they cut out of it
    /// ([`crate::wrap::derive_plan`]).
    #[default]
    Unasked,
    /// None of them is in its way.
    Clear,
    /// Its lines run around one.
    Cut,
}

impl ParaFlow {
    /// Issues #95 / #172 — how many lines of a paragraph of `n` stay above a
    /// page break that has room for `k` of them. `<w:keepLines/>`: all or none.
    /// Widow control: no line stands alone on either side; the last one takes
    /// the one above it along, and a paragraph without two lines for each side
    /// goes on whole (`0`).
    pub fn lines_above(&self, k: usize, n: usize) -> usize {
        if k >= n {
            return n;
        }
        if self.keep_lines {
            return 0;
        }
        if !self.widow_control {
            return k;
        }
        let above = k.saturating_sub(usize::from(n - k == 1));
        if above < 2 { 0 } else { above }
    }
}

impl ParagraphBox {
    /// Sentinel for a paragraph not associated with a source-doc text.
    pub const NO_SOURCE_ID: u32 = u32::MAX;

    /// How high its first lines are, those that no page break parts
    /// ([`ParaFlow::lines_above`]).
    pub(crate) fn least_above_break(&self) -> f32 {
        let n = self.lines.len();
        let least = (1..n).find(|&k| self.flow.lines_above(k, n) > 0);
        let last = least.unwrap_or(n).checked_sub(1);
        last.map_or(0.0, |i| self.lines[i].origin.y + self.lines[i].needs())
    }

    /// Issue #172 — how many of its lines stay above a page break in a cell that
    /// has room for `fit` of them ([`ParaFlow::lines_above`]). The parts of a
    /// line that an object cuts are one (issue #82).
    pub(crate) fn lines_above(&self, fit: usize) -> usize {
        let n = self.lines.len();
        let ends_line = |i: &usize| {
            let Some(next) = self.lines.get(*i) else {
                return true;
            };
            let this = &self.lines[i - 1];
            let parts = !this.segments.is_empty() && !next.segments.is_empty();
            !parts || this.origin.y != next.origin.y
        };
        let ends: Vec<usize> = (1..=n).filter(ends_line).collect();
        let room = ends.partition_point(|&end| end <= fit);
        let above = self.flow.lines_above(room, ends.len());
        above.checked_sub(1).map_or(0, |i| ends[i])
    }

    /// Issue #857 — the box of a hidden paragraph: no line, no height. It
    /// only keeps a container's boxes parallel to its model blocks; whoever
    /// stacks it gives it no spacing, and the next block stands under the
    /// one before it ([`LayoutBlock::last_shown`]).
    pub fn collapsed(width: f32, direction: ShapingDirection) -> Self {
        ParagraphBox {
            origin: Point::default(),
            size: Size { width, height: 0.0 },
            lines: Vec::new(),
            direction,
            marker: None,
            source_paragraph_id: Self::NO_SOURCE_ID,
            fields: Vec::new(),
            page_break_after_line: Vec::new(),
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: ParaFlow::default(),
            review_mark: None,
            source: None,
        }
    }

    /// The colour of its tracked mark's pilcrow ([`ReviewMarks::pilcrow`]).
    pub fn pilcrow(&self) -> Option<[u8; 4]> {
        self.review_mark.as_ref()?.pilcrow
    }

    /// Issue #857 — whether this is a hidden paragraph's box
    /// ([`Self::collapsed`]).
    pub fn is_collapsed(&self) -> bool {
        self.lines.is_empty() && self.size.height == 0.0
    }

    /// Every line of letters the paragraph paints: its number's, then those of
    /// its text, each followed by the small texts over its words (issue #1189).
    /// With each the point its origin counts from.
    pub fn painted_lines(&self) -> impl Iterator<Item = (&LineBox, Point)> {
        let number = self.marker.iter().map(|m| &m.line);
        number.chain(&self.lines).flat_map(|line| {
            let over = line.runs.guides().iter();
            let over = over.map(|guide| (&guide.line, line.foot()));
            std::iter::once((line, Point::default())).chain(over)
        })
    }

    /// Issue #885 — the lines that hold the text: all of them but the one a
    /// list number has to itself where its text has no room behind it. No
    /// caret stands on that one.
    pub fn text_lines(&self) -> &[LineBox] {
        match self.lines.as_slice() {
            [number, text @ ..]
                if number.runs.is_empty()
                    && text
                        .first()
                        .is_some_and(|l| l.source_start == number.source_start) =>
            {
                text
            }
            lines => lines,
        }
    }

    /// Issue #885 — from the leading edge of the number to where the text of
    /// the first line starts: the number and what follows it. 0 without a
    /// number.
    pub fn number_advance(&self) -> f32 {
        let (Some(number), Some(first)) = (&self.marker, self.lines.first()) else {
            return 0.0;
        };
        let number = &number.line;
        match self.direction {
            ShapingDirection::Ltr => first.origin.x - number.origin.x,
            ShapingDirection::Rtl => {
                (number.origin.x + number.width) - (first.origin.x + first.width)
            }
        }
    }
}

/// Text a page shows beside its paragraphs' own: the number of a list item
/// ([`ParagraphBox::marker`]) or of a line ([`PageDecor::line_numbers`]). A
/// line like any other for whoever paints it, but no byte of the paragraph is
/// in it: the caret, the selection and hit-testing pass it by.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkerBox {
    /// Placed like a line of the paragraph (a line number: of the page), on
    /// the baseline of the line it belongs to and as high as that one. The
    /// `source_range`s of its runs count bytes of [`Self::text`].
    pub line: LineBox,
    /// What it reads (`"1."`, `"•"`).
    pub text: String,
}

/// Top-level page child — Phase 5 PR 2. The page-build pipeline emits one
/// `LayoutBlock` per `engine::Block`. Tables, like paragraphs, carry their
/// own `origin` relative to the page content area.
#[derive(Debug, Clone, PartialEq)]
pub enum LayoutBlock {
    Paragraph(ParagraphBox),
    Table(TableBox),
}

impl LayoutBlock {
    /// What of the block's height must have room on a page (`LineBox::needs`
    /// of its last line).
    pub fn needs(&self) -> f32 {
        let hangs = self.as_paragraph().map_or(0.0, ParagraphBox::hangs);
        self.depth() - hangs
    }

    /// Issues #83 / #169 — overflow clipping for a container that does
    /// not grow (a text box, an exact-height table row): this block with
    /// every line starting at or past `limit` (container-content-relative
    /// y) removed. `None` when nothing needs cutting — or the block is a
    /// table, which the caller keeps or drops whole by its origin. Shared
    /// by the renderer and the PDF exporter so both drop the same lines.
    pub fn clip_lines_at(&self, limit: f32) -> Option<LayoutBlock> {
        let LayoutBlock::Paragraph(p) = self else {
            return None;
        };
        let keep = p
            .lines
            .iter()
            .take_while(|l| p.origin.y + l.origin.y < limit)
            .count();
        if keep == p.lines.len() {
            return None;
        }
        let mut cut = p.clone();
        cut.lines.truncate(keep);
        Some(LayoutBlock::Paragraph(cut))
    }

    pub fn origin(&self) -> Point {
        match self {
            LayoutBlock::Paragraph(p) => p.origin,
            LayoutBlock::Table(t) => t.origin,
        }
    }
    pub fn set_origin(&mut self, o: Point) {
        match self {
            LayoutBlock::Paragraph(p) => p.origin = o,
            LayoutBlock::Table(t) => t.origin = o,
        }
    }
    pub fn size(&self) -> Size {
        match self {
            LayoutBlock::Paragraph(p) => p.size,
            LayoutBlock::Table(t) => t.size,
        }
    }
    /// Issue #173 — the block's horizontal offset within its band:
    /// [`TableBox::placement_dx`] for a table, `0.0` for a paragraph
    /// (whose indents and alignment live inside its own box).
    pub fn placement_dx(&self) -> f32 {
        match self {
            LayoutBlock::Paragraph(_) => 0.0,
            LayoutBlock::Table(t) => t.placement_dx,
        }
    }
    /// Issue #460 — the logical column of `columns` this block flows in.
    pub fn column_in(&self, columns: &engine::ColumnLayout) -> usize {
        columns.index_of_origin(self.origin().x - self.placement_dx())
    }
    /// The paragraph spacing the block was stacked with, `(before, after)`
    /// ([`ParaFlow`]); a table carries none.
    pub fn flow_spacing(&self) -> (f32, f32) {
        match self {
            LayoutBlock::Paragraph(p) => (p.flow.space_before, p.flow.space_after),
            LayoutBlock::Table(_) => (0.0, 0.0),
        }
    }

    /// Issue #857 — whether this block is a hidden paragraph's
    /// ([`ParagraphBox::collapsed`]).
    pub fn is_collapsed(&self) -> bool {
        self.as_paragraph().is_some_and(ParagraphBox::is_collapsed)
    }

    /// Issue #857 — the last of `stacked` that shows: what the next block
    /// stands under. A hidden paragraph between two others does not
    /// separate them.
    pub fn last_shown(stacked: &mut [LayoutBlock]) -> Option<&mut LayoutBlock> {
        stacked.iter_mut().rev().find(|b| !b.is_collapsed())
    }

    pub fn as_paragraph(&self) -> Option<&ParagraphBox> {
        match self {
            LayoutBlock::Paragraph(p) => Some(p),
            _ => None,
        }
    }
    pub fn as_table(&self) -> Option<&TableBox> {
        match self {
            LayoutBlock::Table(t) => Some(t),
            _ => None,
        }
    }
}

/// Issue #826 — THE rule for the gap between two neighbouring blocks of one
/// flow: how the space after the upper one and the space before the lower
/// one combine. Every flow asks it — the paginator (body, a balanced
/// column, a relocated keep chain) and, through [`StackCursor`], a table
/// cell, a note, a text box and a header / footer band.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum GapRule {
    /// Word's rule (measured in Word for the web): the LARGER of the two.
    #[default]
    Larger,
    /// `<w:doNotUseHTMLParagraphAutoSpacing/>` (Word's "Don't use HTML
    /// paragraph auto spacing" option): the two add up.
    Sum,
}

impl GapRule {
    /// The gap between a block with `after` below it and the next one,
    /// which asks for `before` above itself.
    pub fn between(self, after: f32, before: f32) -> f32 {
        after + self.added_before(after, before)
    }

    /// What `before` still adds to a cursor that already stands `after`
    /// below the block above (`0.0` at the top of a column or container,
    /// where `before` counts whole).
    pub fn added_before(self, after: f32, before: f32) -> f32 {
        match self {
            GapRule::Larger => (before - after).max(0.0),
            GapRule::Sum => before,
        }
    }

    /// How much of the two spaces is one and the same room: what a stack
    /// whose parts were measured with both of them (the notes of a band)
    /// closes up between two parts.
    pub fn shared(self, after: f32, before: f32) -> f32 {
        after + before - self.between(after, before)
    }
}

/// Issues #623 / #826 — the vertical cursor of a container that stacks its
/// blocks without paginating them: a table cell, a note or text-box story,
/// a header / footer band. The first block keeps its space-before under the
/// container's top, the last one its space-after ([`stacked_height`]
/// counts it); between two neighbours the [`GapRule`] decides, as in the
/// body ([`crate::paginate::Paginator::push_block`]).
#[derive(Debug, Clone, Copy, Default)]
pub struct StackCursor {
    y: f32,
    /// The space-after of the last block placed, already part of `y`.
    below: f32,
    rule: GapRule,
}

impl StackCursor {
    pub fn new(rule: GapRule) -> Self {
        Self {
            rule,
            ..Self::default()
        }
    }

    /// Where a block asking for `before` above itself would start.
    pub fn top_for(&self, before: f32) -> f32 {
        self.y + self.rule.added_before(self.below, before)
    }

    /// Place `block` right under `above` (the last block that shows,
    /// [`LayoutBlock::last_shown`]; `None` for the first one) and move past
    /// it. The gap rule says how far apart the
    /// two stand; when they share a border box (issue #648,
    /// [`crate::join_stacked`]) the lower one then moves up by the room the
    /// line between them no longer takes. The spacing is stamped on the box
    /// ([`ParaFlow`]) like the paginator stamps it, so the hit bands and a
    /// row cut at a page boundary see it. `origin.x` is the caller's.
    pub fn place(
        &mut self,
        above: Option<&mut LayoutBlock>,
        block: &mut LayoutBlock,
        before: f32,
        after: f32,
    ) {
        if let LayoutBlock::Paragraph(p) = block {
            p.flow.space_before = before;
            p.flow.space_after = after;
        }
        let y = self.join(above, block, before);
        self.settle(block, y, after);
    }

    /// The first half of [`Self::place`]: join `block` to the border box of
    /// `above` and return where its top lands. For a caller that has to see
    /// whether it fits there before it is placed.
    pub(crate) fn join(
        &self,
        above: Option<&mut LayoutBlock>,
        block: &mut LayoutBlock,
        before: f32,
    ) -> f32 {
        crate::join_stacked(above, block, self.top_for(before))
    }

    /// The second half of [`Self::place`]: put `block` at `y` and move past
    /// it and the space `after` it. Issue #857 — a hidden paragraph takes
    /// nothing: the gap around it is its neighbours' alone.
    pub(crate) fn settle(&mut self, block: &mut LayoutBlock, y: f32, after: f32) {
        let mut o = block.origin();
        o.y = y;
        block.set_origin(o);
        if block.is_collapsed() {
            return;
        }
        self.y = y + block.size().height + after;
        self.below = after;
    }
}

/// Issue #623 — the height a container's stacked `blocks` take up
/// ([`StackCursor`]): down to the last block's bottom edge plus its
/// space-after. Without spacing, the sum of the block heights.
pub fn stacked_height(blocks: &[LayoutBlock]) -> f32 {
    blocks
        .iter()
        .map(|b| b.origin().y + b.size().height + b.flow_spacing().1)
        .fold(0.0_f32, f32::max)
}

/// Issue #318 — deepest table nesting level laid out as a grid. The
/// outermost table of a story is level 0; a table at this level or deeper
/// is flattened to its paragraphs, in document (walk) order, stacked in
/// the cell that holds it — a paint, never a hang — and the layout
/// reports `LayoutDegradeReason::NestingCapped`. Thirty-two levels is
/// far beyond any human-authored document (the deepest in the real-world
/// corpus is four) yet keeps every box-tree walker downstream (paginator,
/// renderer, PDF export, hit-testing) inside a bounded recursion; the
/// model holds typed nesting up to `engine::MAX_TABLE_NESTING` (64 cells,
/// issue #378 — every door keeps it); `InsertTable` stops at this depth.
pub const MAX_TABLE_LAYOUT_DEPTH: u32 = 32;
const _: () = assert!(MAX_TABLE_LAYOUT_DEPTH <= engine::MAX_TABLE_NESTING);

/// A laid-out table block (Phase 5 PR 2). `origin` is relative to the
/// parent `PageBox` content area (or, for a nested table, to its
/// containing `TableCellBox` origin).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableBox {
    pub origin: Point,
    pub size: Size,
    /// Column widths in device px. Length matches the logical column count
    /// from `engine::Table::grid`; cells with `grid_span > 1` consume
    /// multiple entries.
    pub columns: Vec<f32>,
    pub rows: Vec<TableRowBox>,
    /// The table's own four outer borders (`<w:tblBorders>`). The cells at
    /// its sides have them as their edges, so no painter reads them here,
    /// except for the frame of a table whose cells stand apart
    /// ([`TableRowBox::spaced`]); a page break closes the part above it and
    /// opens the one below it with them (issue #923).
    pub outer_borders: engine::CellBorders,
    /// Issue #173 — signed offset of the table's left edge from the left
    /// edge of the band it was laid out for (the column, a cell's content
    /// box, a header/footer band), resolved from `<w:jc>`, `<w:tblInd>`
    /// and `<w:bidiVisual>` by [`crate::place_table`]. Every placement site
    /// sets `origin.x = band x + placement_dx`, so each page part of a
    /// split table keeps the same x. `0.0` = flush with the band's left
    /// edge (the pre-#173 placement of every table).
    pub placement_dx: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableRowBox {
    /// Relative to parent [`TableBox`] origin.
    pub origin: Point,
    pub size: Size,
    pub cells: crate::RowCells,
    /// Audit gap A.M9 — `<w:trPr><w:tblHeader/>` toggle. When `true`,
    /// the paginator clones this row at the top of every page the table
    /// continues onto after a split. Header rows still pay their own
    /// budget on the original page.
    pub header: bool,
    /// Audit gap C.M2 — `<w:trPr><w:cantSplit/>` toggle. Issue #155: a
    /// row that does not fit the rest of the page is cut at a line
    /// boundary (Word's default "allow row to break across pages") unless
    /// this flag is set — then it moves whole to the next page; a flagged
    /// row taller than a whole page is placed atomically and clips
    /// (`DegradeReason::OversizeLine`, issue #91), Word's reading of the
    /// flag. The layout pass also sets it for `<w:trHeight
    /// w:hRule="exact">` rows: an exact-height row never breaks.
    pub cant_split: bool,
    /// Issue #156 — the row stays on the page of the next one: its first
    /// paragraph says "Keep with next".
    pub keep_next: bool,
    /// Issue #91 — index of the model row (`engine::Table::rows`) this
    /// box renders. Equal to the row's position in an unsplit table; a
    /// continuation fragment re-bases its rows and a repeated header
    /// clone keeps its source header's index, so hit-testing maps every
    /// fragment row back to the right model row.
    pub source_row: u32,
    /// Issue #1429 — the first row that shows of a table whose first row does
    /// not (issue #915). Ask [`Self::opens_table`].
    pub first_shown: bool,
    /// Issue #1071 — the paragraphs in the row's cells are numbered
    /// ([`ParagraphBox::source_paragraph_id`]) from this one on: a row that is
    /// taken over from the last layout keeps its cells wherever it stands. 0
    /// where they have the numbers of the document.
    pub first_paragraph: u32,
    /// Issue #169 — `<w:trHeight w:hRule="exact">`: `size.height` IS the
    /// declared height (the row neither grows to fit its content nor
    /// shrinks below it), and content that overflows it is clipped to
    /// each cell's rect by the renderer and the PDF exporter. `false`
    /// for `atLeast` / `auto` rows, which grow to fit (nothing to clip).
    /// Exact rows are also `cant_split` (issue #155).
    pub exact_height: bool,
    /// Issue #1357 — how high the row is at least ([`Self::own_height`]), as its
    /// `<w:trHeight>` says. Of a row that a page break cuts, the part below has
    /// what the part above left of it. `0`: the row says nothing, or an exact
    /// height, which no break cuts.
    pub at_least: f32,
    /// Issue #875 — how much of the row's height its `<w:trHeight>` does not
    /// count, the room that closes the table aside: the line above it, or all
    /// the lines and the space around cells that stand apart (issue #877). None
    /// of an exact height, but for the frame above such cells.
    pub beside: f32,
    /// Issue #875 — the room of the line the row begins with, part of its
    /// height (an `exact` height holds it) and of its cells' `padding_top`:
    /// the thicker one of its own top border and the bottom border of the
    /// row above it ON THE PAGE. A page break puts another row there, or
    /// none (`stand_under` in [`crate::table_border`]).
    pub border_above: f32,
    /// Issue #875 — the thickness of the row's bottom border where another
    /// row follows: the line is that row's top border, whose room its cells
    /// have in their `padding_top`.
    pub border_below: f32,
    /// Issue #923 — the room above the row where it opens a part of the
    /// table (nothing stands above it on its page), and below it where it
    /// closes one: the table's own outer border stands there, unless the
    /// cells have one of their own.
    pub border_opening: f32,
    pub border_closing: f32,
    /// [`Self::border_closing`] is part of `size.height` (and of the cells'
    /// heights and `padding_bottom`): the row ends its table, or the part of
    /// it above a page break ([`crate::close_last_row`]).
    pub closed: bool,
    /// Issue #877 — `<w:tblCellSpacing>`: the table's cells stand apart.
    /// Each has a box of its own inside its place in the grid
    /// ([`TableCellBox::gap`]) with four lines of its own, and the table's
    /// outer borders go around them all; opening and closing a part is the
    /// room of that frame and of the space beside it.
    pub spaced: bool,
    /// Issue #47 — the row itself is a tracked change (inserted, deleted), so
    /// all of its lines count as changed ([`crate::change_bars`]).
    pub changed: bool,
    /// Issue #131 — a header row's copy on top of a later part of its table.
    /// It shows the marks of its notes again; the notes stand once, where the
    /// row itself is.
    pub repeated: bool,
}

/// Issue #877 — the space around a cell's own box, inside its place in the
/// grid. Nothing where the cells of a table share their lines.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CellGap {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TableCellBox {
    /// Relative to parent [`TableRowBox`] origin.
    pub origin: Point,
    pub size: Size,
    /// The first grid column the cell stands on
    /// (`engine::TableRow::grid_extents`): a row may skip columns in front
    /// of its first cell (issue #986), so no sum over the cells says it.
    pub grid_col: u32,
    pub grid_span: u8,
    pub v_merge: engine::VMergeRole,
    pub borders: engine::CellBorders,
    /// The colour behind the cell: what its text stands on.
    pub shading: Option<[u8; 4]>,
    /// Issue #1060 — the lines of its shading's pattern; `shading` is then
    /// what they add up to ([`Self::shade`]).
    pub shade_lines: Option<engine::ShadeLines>,
    /// Recursive content — paragraphs and nested tables. Phase 5 PR 2
    /// recursion bound: practical 8 levels (matches Word). Deeper
    /// nesting silently truncates with a placeholder.
    pub content: Vec<LayoutBlock>,
    /// Phase 2 audit (gap B.1/B.2) — effective inner padding in layout
    /// pixels, already resolved against `<w:tcMar>` / `<w:tblCellMar>`
    /// / Word stock defaults by the layout solver. The renderer
    /// offsets content origin by `(left, top)` and the cell's size
    /// already includes `(left + right, top + bottom)` of padding.
    /// Issue #875 — with the room of the cell's borders (see
    /// [`crate::table_border`]): `top` holds the row's top border.
    pub padding_left: f32,
    pub padding_top: f32,
    pub padding_right: f32,
    pub padding_bottom: f32,
    /// Issue #91 — index of the model cell block `content[0]` renders.
    /// 0 for an unsplit cell; the continuation of a row split inside its
    /// cells starts mid-cell (a paragraph cut at a line boundary keeps
    /// its own index, like a body paragraph split across pages).
    pub content_offset: u32,
    /// Issue #1053 — the model cell (row, cell index) `content` comes from
    /// where that is not the one the box stands for: a cell merged over rows
    /// that a page break parts goes on with its text beside the later ones.
    pub content_of: Option<(u32, u32)>,
    /// Issue #877 — part of the paddings above.
    pub gap: CellGap,
    /// Issue #923 — whether the cell's top / its bottom edge is the table's
    /// line rather than a border of the cell or of its style region: at a
    /// page break such an edge is the table's outer border.
    pub table_lines: [bool; 2],
    /// Issue #1061 — its text is turned: `content` lies in a space of its own
    /// ([`Self::content_transform`]).
    pub turn: Option<crate::cell_turn::CellTurn>,
}

impl TableBox {
    /// The rows without the copies of heading rows a page repeats. Word locks
    /// those (a heading row is changed on the first page of its table), so no
    /// caret, click or selection knows them (issue #1072).
    pub fn own_rows(&self) -> impl DoubleEndedIterator<Item = &TableRowBox> + Clone {
        self.rows.iter().filter(|r| !r.repeated)
    }
}

impl TableRowBox {
    /// Whether the table begins with this row, or with this part or copy of
    /// it. Its number in the document does not say so: rows nothing of which
    /// shows may stand in front of it.
    pub fn opens_table(&self) -> bool {
        self.source_row == 0 || self.first_shown
    }

    /// How high the row is, or this part of it, as `<w:trHeight>` would say it.
    pub fn own_height(&self) -> f32 {
        self.size.height - self.closing() - self.beside
    }

    /// The model cell (row, cell index) whose content the box of the row's
    /// cell `index` shows.
    pub fn source_cell(&self, index: usize) -> (u32, u32) {
        let own = (self.source_row, index as u32);
        self.cells
            .get(index)
            .and_then(|c| c.content_of)
            .unwrap_or(own)
    }
}

impl TableCellBox {
    /// The box the cell's fill and lines belong to, in the space of its row:
    /// its place in the grid, or inside it where the cells stand apart
    /// (issue #877).
    pub fn frame(&self) -> (Point, Size) {
        let g = self.gap;
        (
            Point {
                x: self.origin.x + g.left,
                y: self.origin.y + g.top,
            },
            Size {
                width: (self.size.width - g.left - g.right).max(0.0),
                height: (self.size.height - g.top - g.bottom).max(0.0),
            },
        )
    }

    /// What the cell is painted with.
    pub fn shade(&self) -> Option<engine::Shade> {
        self.shading.map(|rgba| engine::Shade {
            rgba,
            lines: self.shade_lines,
        })
    }

    /// Issue #648 — the horizontal extent the cell's paragraph borders may
    /// paint in, in the space its content origins live in: the cell's own
    /// box. A paragraph border stands in the cell padding; one that would
    /// reach past the cell edge is not drawn (Word clips it to the cell).
    pub fn decor_clip(&self) -> Option<(f32, f32)> {
        if self.turn.is_some() {
            let [x0, _, x1, _] = self.edges_in_content(false);
            return Some((x0, x1));
        }
        Some((
            self.gap.left - self.padding_left,
            self.size.width - self.gap.right - self.padding_left,
        ))
    }

    /// Where the cell's box ends, below its content's origin: what an
    /// `exact` row cuts its content at.
    pub fn content_limit(&self) -> f32 {
        if self.turn.is_some() {
            return self.edges_in_content(false)[3];
        }
        self.size.height - self.gap.bottom - self.padding_top
    }
}

/// Which header/footer slot a page resolved (issue #74). Lives here
/// (not `paginate`) because [`PageBox`] carries it; `paginate`
/// re-exports for its historical path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeaderRole {
    #[default]
    Default,
    First,
    Even,
}

/// A laid-out page — one element of the box tree the renderer consumes.
/// Phase 6 turned the engine output into `Vec<PageBox>`: the paginator emits
/// one `PageBox` per flow page; sections that change geometry produce a
/// fresh `PageBox` with the new `size` / `margins`.
#[derive(Debug, Clone, PartialEq)]
pub struct PageBox {
    pub size: Size,
    pub margins: Margins,
    /// Issue #647 — layout units per point of this page: the scale every
    /// coordinate in it was multiplied by (`1.0` for PDF; 4/3 × the device
    /// pixel ratio × the zoom on screen). Whatever is painted in absolute
    /// points outside the boxes' own geometry — border widths, the note
    /// and column separator rules — multiplies by it.
    pub scale: f32,
    pub blocks: Vec<LayoutBlock>,
    /// Phase 6 — paragraph plain text for the section's `<w:headerReference>`,
    /// painted in the top margin band on every page of the section. `None`
    /// for sections with no header reference, or when the header part is
    /// missing from the archive.
    pub header: Option<HeaderFooterBox>,
    /// Mirror of `header`, painted in the bottom margin band.
    pub footer: Option<HeaderFooterBox>,
    /// Phase 3 (#39) — `<w:pgMar w:header>`: distance from the page's top
    /// edge to the header band's top, in the page's own units (already
    /// scaled with `size` / `margins`). Previously parsed + threaded to
    /// the paginator but dropped here, leaving the renderer on a
    /// hardcoded fraction of the margin.
    pub header_offset: f32,
    /// `<w:pgMar w:footer>`: distance from the page's bottom edge to the
    /// footer band's bottom.
    pub footer_offset: f32,
    /// Phase 8a / issue #80 — footnote band. Each entry is the laid-out
    /// body (or the page's share of a split body) of one `<w:footnote>`
    /// whose `<w:footnoteReference>` lands in this page's body content —
    /// plus, at the head of the band, the continuation of a note split
    /// off the previous page. Painted in band order below the body at
    /// [`NoteBand::y`], separated from it by a rule.
    pub footnotes: NoteBand,
    /// Issue #80 — endnote band: the notes `<w:endnotePr><w:pos>` collects
    /// at this section's / the document's end. Flows beneath the body's
    /// last line (never page-bottom anchored) and continues onto the
    /// following pages like a footnote continuation.
    pub endnotes: NoteBand,
    /// Issue #74 — the header/footer slot this page resolved at flush
    /// time. Enter-header/footer derives the double-clicked page's
    /// role from this instead of re-deriving parity in a second place.
    pub hf_role: HeaderRole,
    /// Issue #43 — the FORMATTED (displayed) page number, exactly what
    /// a PAGE field on this page renders (pgNumType-rebased). The
    /// field-resolution reshape pass and Even/Odd filler logic read it.
    pub page_number: u32,
    /// Issue #69 — every floating object whose anchor landed on this
    /// page, already positioned (page-relative). Resolved by the
    /// paginator at flush time from the sentinel glyphs in `blocks` and
    /// the bands; the renderer paints `behind_doc` entries under the
    /// content and the rest over it, each group in `z_order`. Empty for
    /// documents without floats — the fingerprint / fast-path checks
    /// treat an empty list as "no geometry", so fixed-geometry documents
    /// keep their pinned values.
    pub floats: Vec<FloatBox>,
    /// Issue #328 — page-level decorations outside the flow: the
    /// section's page border box and its line numbers. Empty for
    /// documents without either (no geometry for the fingerprint).
    pub decor: PageDecor,
}

/// Issue #328 — what a page paints besides its flow: the `<w:pgBorders>`
/// box and the `<w:lnNumType>` numbers. Filled by the engine after
/// pagination (a pure function of the placed lines), painted by the
/// renderer and the PDF exporter (as artifacts — never document
/// content).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PageDecor {
    /// Issue #860 — the page's colour, over the whole page and under
    /// everything on it. `None`: white paper.
    pub background: Option<[u8; 3]>,
    /// Issue #935 — what lies over that colour, as large as the page and under
    /// everything on it: a gradient, a picture, a texture.
    pub fill: Option<std::sync::Arc<crate::DrawingBox>>,
    pub borders: Option<PageBorderBox>,
    /// One shaped number per numbered line, page-relative.
    pub line_numbers: Vec<MarkerBox>,
    /// Issue #460 — the page's column regions, stamped by the paginator at
    /// flush: which blocks flow in which column layout (a continuous section
    /// break can put a one-column title above a two-column body on one page,
    /// and text of other side margins below it, issue #1003). Empty for a
    /// page whose blocks all flow in one column across the text area.
    /// The column geometry is already in the blocks' origins, so this
    /// joins the fingerprint only through a separator line
    /// ([`ColumnRegion::separator_rules`]).
    pub columns: Vec<ColumnRegion>,
    /// Issue #872 — the edges whose margin is exact, stamped by the
    /// paginator like the column regions (the body's place is already in
    /// the blocks' origins). [`PageBox::body_top`] and
    /// [`PageBox::body_bottom`] read it.
    pub exact_margins: engine::ExactMargins,
    /// Issue #1327 — how far down the text went for its section's vertical
    /// alignment, stamped by the paginator (the blocks stand there): what is
    /// placed on the page moves with it.
    pub text_down: f32,
    /// Issue #47 — how the bars beside the page's changed lines look. The
    /// bars: [`PageBox::change_bars`].
    pub change_bars: crate::change_bars::ChangeBarLook,
    /// Issue #1006 — the page's number as a `PAGE` field shows it, stamped by
    /// the paginator for what is laid out behind it (text boxes). `None`
    /// where fields do not show their values (the field-code view).
    pub number: Option<String>,
    /// Issue #1317 — what the page says of itself that only the pages around
    /// it tell, stamped by the caller: its section, the chapter it is in.
    pub texts: engine::PageTexts,
    /// Issue #983 — the blocks that are dropped letters and reach below their
    /// own text: the lines behind it run beside them
    /// ([`crate::dropped_letter`]).
    pub letters: Vec<usize>,
    /// Issue #185 — the blocks that are tables beside the text.
    pub beside: Vec<crate::TableBeside>,
    /// Issue #1360 — where the objects of the header and the footer stood when
    /// the text of the page was laid out around them.
    pub band_objects: Vec<Point>,
}

impl PageDecor {
    /// Borders and line numbers — what a page paints besides its flow
    /// that is not part of the column structure (issue #328's set; the
    /// #460 regions are hashed on their own).
    pub fn is_empty(&self) -> bool {
        self.borders.is_none() && self.line_numbers.is_empty()
    }
}

/// Issue #460 — one run of a page's blocks that flows in one column
/// layout: blocks `first_block ..` up to the next region's `first_block`
/// (or the page's end). Geometry is content-relative (x from the text
/// area's left edge, y from its top), in the page's units.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnRegion {
    pub first_block: usize,
    pub layout: engine::ColumnLayout,
    /// The last logical column that holds a block of the region.
    pub last_column: usize,
    /// Top of the region's first line and bottom of its deepest column.
    pub top: f32,
    pub bottom: f32,
}

/// The column a block of a page flows in ([`PageBox::column_of`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageColumn {
    /// Its place in the order the text runs in: the part of the page (one per
    /// section on it), then the column, which counts from the right in a
    /// right-to-left section.
    pub order: (usize, usize),
    /// Where it stands, content-relative.
    pub band: engine::ColumnBand,
    /// The columns it is one of.
    pub of: ColumnsBeside,
}

/// The columns that stand beside each other in one part of a page, wherever
/// on it: those of a section are the same on all its pages.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ColumnsBeside {
    pub count: usize,
    /// How wide they are together, the gaps between them included.
    pub width: f32,
    /// There are several, and the text begins in the one on the right.
    pub from_right: bool,
}

/// Issue #460 — stroke width of the `w:sep` line between columns (the
/// footnote separator's weight), in POINTS: a painter multiplies it by
/// [`PageBox::scale`] (issue #647). Paint and PDF share it.
pub const COLUMN_RULE_WIDTH: f32 = 0.75;

impl ColumnRegion {
    /// The `w:sep` lines of this region: `(x, top, bottom)` per gap up to
    /// the last column the text reaches (Word draws none beside an empty
    /// one, issue #729), content-relative, spanning the region's deepest
    /// column. Empty without a separator.
    pub fn separator_rules(&self) -> Vec<(f32, f32, f32)> {
        if !self.layout.has_separator() || self.bottom <= self.top {
            return Vec::new();
        }
        self.layout
            .separator_xs()
            .into_iter()
            .take(self.last_column)
            .map(|x| (x, self.top, self.bottom))
            .collect()
    }
}

impl PageBox {
    /// Issue #460 — the column band block `block_idx` flows in: its
    /// content-relative x and width. A block outside every column region
    /// flows across the whole text area. THE lookup the float resolver and
    /// engine-wasm's hit-test click bands share.
    pub fn column_band_of(&self, block_idx: usize) -> engine::ColumnBand {
        self.column_of(block_idx).band
    }

    /// Epic #555 row 40 — [`Self::column_band_of`] with the column's place
    /// among the page's columns.
    pub fn column_of(&self, block_idx: usize) -> PageColumn {
        let part = self.part_of(block_idx);
        let region = part.map(|i| (i, &self.decor.columns[i].layout));
        let (Some((part, layout)), Some(block)) = (region, self.blocks.get(block_idx)) else {
            let width = self.size.width - self.margins.left - self.margins.right;
            return PageColumn {
                order: (0, 0),
                band: engine::ColumnBand { x: 0.0, width },
                of: ColumnsBeside {
                    count: 1,
                    width,
                    from_right: false,
                },
            };
        };
        let column = block.column_in(layout);
        PageColumn {
            order: (part + 1, column),
            band: layout.column(column),
            of: ColumnsBeside {
                count: layout.count(),
                width: layout.text_area().width,
                from_right: layout.is_multi() && layout.is_rtl(),
            },
        }
    }

    /// Which of the page's column regions block `block_idx` is in.
    fn part_of(&self, block_idx: usize) -> Option<usize> {
        let regions = &self.decor.columns;
        regions.iter().rposition(|r| r.first_block <= block_idx)
    }

    fn region_of(&self, block_idx: usize) -> Option<&ColumnRegion> {
        self.part_of(block_idx).map(|i| &self.decor.columns[i])
    }

    /// Issue #1003 — the left and right margins of the section block
    /// `block_idx` belongs to: the page's, unless the section shares a page
    /// it did not open and has side margins of its own.
    pub fn side_margins_of(&self, block_idx: usize) -> (f32, f32) {
        let page = (self.margins.left, self.margins.right);
        let Some(area) = self.region_of(block_idx).map(|r| r.layout.text_area()) else {
            return page;
        };
        let left = page.0 + area.x;
        let right = self.size.width - left - area.width;
        if (left - page.0).abs() < 0.01 && (right - page.1).abs() < 0.01 {
            page
        } else {
            (left, right)
        }
    }
}

/// Issue #328 — one page's border box: the rectangle the edge strokes
/// are centred on (page-relative, already resolved from `w:offsetFrom`
/// and each edge's `w:space`) and the strokes.
#[derive(Debug, Clone, PartialEq)]
pub struct PageBorderBox {
    pub origin: Point,
    pub size: Size,
    pub edges: engine::CellBorders,
    /// `w:zOrder="back"` — painted beneath the page's content.
    pub behind: bool,
}

impl PageBox {
    /// Phase 3 (#39) — page-relative Y of the header band's top. THE
    /// single source of band placement: `render::scene` paints with it
    /// and engine-wasm's story hit-testing/caret geometry reads the
    /// same method, so paint and hit-test cannot diverge.
    pub fn header_band_top(&self) -> f32 {
        self.header_offset
    }

    /// Page-relative Y of the footer band's top: the band's laid-out
    /// content bottom-anchors at `footer_offset` above the page's
    /// bottom edge (Word's "Footer from Bottom" semantics). Overflow
    /// expansion for bands taller than the margin is out of scope —
    /// tracked as a follow-up.
    pub fn footer_band_top(&self) -> f32 {
        let content_h = self
            .footer
            .as_ref()
            .map_or(0.0, HeaderFooterBox::content_height);
        self.size.height - self.footer_offset - content_h
    }

    /// Page-relative Y where the page's body begins: at the top margin, or
    /// below a header that needs more room than the margin leaves (issue
    /// #71: the paginator opens the page at that depth) — unless the margin
    /// is exact (issue #872: the header prints over the text).
    pub fn body_top(&self) -> f32 {
        let margin = self.margins.top;
        if self.decor.exact_margins.top {
            return margin;
        }
        let header = self
            .header
            .as_ref()
            .map_or(0.0, HeaderFooterBox::content_height);
        margin.max(self.header_band_top() + header)
    }

    /// Page-relative Y where the page's body ends: the twin of
    /// [`Self::body_top`] for the bottom margin and the footer.
    pub fn body_bottom(&self) -> f32 {
        let margin = self.size.height - self.margins.bottom;
        if self.decor.exact_margins.bottom {
            return margin;
        }
        margin.min(self.footer_band_top())
    }
}

/// Issue #80 — one note band on a page: the entries in band order plus
/// where the band sits. `y` is page-relative (top edge of the FIRST
/// entry; the separator rule paints above it). THE single source of band
/// placement: paint, PDF and note hit-testing all read it, so pixels and
/// caret geometry cannot diverge.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NoteBand {
    pub entries: Vec<FootnoteEntry>,
    /// Page-relative Y of `entries[0]`'s top. `0.0` when empty.
    pub y: f32,
    /// `true` when the band opens with a note continued from the
    /// previous page: its separator's line is as wide as the text.
    pub continuation: bool,
    /// Issue #928 — the separator over it.
    pub separator: NoteSeparator,
    /// Issue #722 — the columns notes stand in, none for notes as wide as the
    /// text: `first_block` is the first entry in them, `top` and `bottom` count
    /// from the band's top.
    pub columns: Vec<ColumnRegion>,
    /// Issue #1183 — the entries with text of the page above them, each with
    /// the separator over it: sections that share the page have endnotes of
    /// their own there.
    pub reopened: Vec<(usize, NoteSeparator)>,
}

impl NoteBand {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The band's separator line as a page-relative `(x, top, width,
    /// height)` rect. `None` for an empty band and for a separator without a
    /// line. Paint and PDF share it. It stands over the first note; over
    /// notes in columns it has the room of all of them (issue #929, measured:
    /// 2 inches over columns of 63 pt).
    pub fn separator_rule(&self, page: &PageBox) -> Option<(f32, f32, f32, f32)> {
        self.rule_over(0, &self.separator, self.continuation, page)
    }

    /// Every separator line of the band: that one, and those over the notes
    /// that follow text (issue #1183).
    pub fn separator_rules(&self, page: &PageBox) -> Vec<(f32, f32, f32, f32)> {
        let again = self.reopened.iter();
        let again = again.filter_map(|(i, separator)| self.rule_over(*i, separator, false, page));
        self.separator_rule(page).into_iter().chain(again).collect()
    }

    fn rule_over(
        &self,
        entry: usize,
        separator: &NoteSeparator,
        continued: bool,
        page: &PageBox,
    ) -> Option<(f32, f32, f32, f32)> {
        let note = self.entries.get(entry)?;
        let mut columns = self.columns.iter().filter(|c| c.first_block == entry);
        let area = columns.next().map_or(
            engine::ColumnBand {
                x: note.origin.x,
                width: note.width,
            },
            |c| c.layout.text_area(),
        );
        let y = self.y + note.origin.y;
        let (x, top, width, height) = separator.rule(area.width, y, continued, page.scale)?;
        Some((page.margins.left + area.x + x, top, width, height))
    }

    /// Issue #722 — the lines between columns of notes, as page-relative
    /// `(x, top, width, height)` rects. Paint and PDF share them.
    pub fn column_rules(&self, page: &PageBox) -> Vec<(f32, f32, f32, f32)> {
        let width = COLUMN_RULE_WIDTH * page.scale;
        let rules = self.columns.iter().flat_map(ColumnRegion::separator_rules);
        rules
            .map(|(x, top, bottom)| {
                let x = page.margins.left + x - width / 2.0;
                (x, self.y + top, width, bottom - top)
            })
            .collect()
    }

    /// Total laid-out height of the band's entries (no separator gap).
    pub fn content_height(&self) -> f32 {
        self.entries
            .iter()
            .map(|e| e.origin.y + e.content_height())
            .fold(0.0, f32::max)
    }

    /// Every paragraph box in the band, recursing through table cells.
    pub fn for_each_paragraph<'a>(&'a self, f: &mut impl FnMut(&'a ParagraphBox)) {
        for e in &self.entries {
            e.for_each_paragraph(f);
        }
    }

    /// Mutable twin of [`Self::for_each_paragraph`].
    pub fn for_each_paragraph_mut(&mut self, f: &mut impl FnMut(&mut ParagraphBox)) {
        for e in &mut self.entries {
            e.for_each_paragraph_mut(f);
        }
    }
}

/// Phase 8a / issue #80 — one laid-out note inside a [`NoteBand`]: the
/// note's block model laid out at [`Self::width`], with the self-mark
/// shaped into the first paragraph. `origin` is band-relative; block
/// origins are entry-relative.
#[derive(Debug, Clone, PartialEq)]
pub struct FootnoteEntry {
    /// The note's OOXML `w:id` (a key into the engine's story map).
    pub id: u32,
    pub kind: engine::NoteKind,
    /// The displayed number (`"1"`, `"iv"`, …) — informational; the
    /// glyphs already carry it.
    pub marker: String,
    pub origin: Point,
    /// How wide the column is the note stands in: its section's text area, or
    /// one of its columns (issue #722). `origin.x` is its left edge.
    pub width: f32,
    pub blocks: Vec<LayoutBlock>,
    /// Story-block index of `blocks[0]` inside the note body — `0` for a
    /// whole note or a head; a continuation resumes at the block the
    /// split cut (a mid-paragraph cut repeats that block's index, the
    /// fragment's glyph clusters being offsets into the full text).
    /// Note hit-testing maps entry block `j` to story block
    /// `first_block_index + j`.
    pub first_block_index: u32,
    /// This entry continues a note whose head sat on the previous page, or in
    /// the column before.
    pub continued_from_previous: bool,
    /// This entry is the head of a note that continues on the next page
    /// (its blocks may end with the continuation-notice story).
    pub continues_on_next: bool,
}

impl FootnoteEntry {
    /// Entry-relative bottom: the last block's edge plus the space under it
    /// (issue #980, as in every container: [`stacked_height`]). A slice that
    /// goes on on the next page ends at its text.
    pub fn content_height(&self) -> f32 {
        if self.continues_on_next {
            return self
                .blocks
                .iter()
                .map(|b| b.origin().y + b.size().height)
                .fold(0.0, f32::max);
        }
        stacked_height(&self.blocks)
    }

    /// Every paragraph box in the entry, recursing through table cells.
    pub fn for_each_paragraph<'a>(&'a self, f: &mut impl FnMut(&'a ParagraphBox)) {
        for_each_paragraph_in_blocks(&self.blocks, f);
    }

    /// Mutable twin of [`Self::for_each_paragraph`].
    pub fn for_each_paragraph_mut(&mut self, f: &mut impl FnMut(&mut ParagraphBox)) {
        for_each_paragraph_in_blocks_mut(&mut self.blocks, f);
    }
}

/// A laid-out header / footer band. Issue #72 widened it from a flat
/// `Vec<ParagraphBox>` to the body's own [`LayoutBlock`] list so a
/// `<w:tbl>` inside a header part lays out, paints and hit-tests with
/// the same table machinery the body uses.
#[derive(Debug, Clone, PartialEq)]
pub struct HeaderFooterBox {
    /// Each laid-out block in the band. Origins are relative to the
    /// band's top-left.
    pub blocks: BandBlocks,
    /// Issue #43 — the OOXML relationship id of the part this band was
    /// laid from. The per-page field-resolution reshape re-derives the
    /// SOURCE blocks from it (`doc.headers[rid]`), so a page's band can
    /// re-lay with that page's resolved PAGE/NUMPAGES text without any
    /// page→section→role bookkeeping. `None` for synthetic test bands.
    pub source_rid: Option<String>,
}

impl HeaderFooterBox {
    /// Phase 3 (#39) — the band content's laid-out height: the deepest
    /// block bottom edge, band-relative, plus the last paragraph's
    /// space-after (issue #816, like a cell's content). Feeds
    /// [`PageBox::footer_band_top`]'s bottom-anchoring and the room a tall
    /// band takes from the body.
    pub fn content_height(&self) -> f32 {
        stacked_height(&self.blocks)
    }

    /// Every paragraph box in the band, recursing through table cells —
    /// the iteration shape the field evaluator and PDF exporter share.
    pub fn for_each_paragraph<'a>(&'a self, f: &mut impl FnMut(&'a ParagraphBox)) {
        for_each_paragraph_in_blocks(&self.blocks, f);
    }

    /// Mutable twin of [`Self::for_each_paragraph`] — the paginator's
    /// per-page field stamping walks this.
    pub fn for_each_paragraph_mut(&mut self, f: &mut impl FnMut(&mut ParagraphBox)) {
        for_each_paragraph_in_blocks_mut(&mut self.blocks, f);
    }
}

/// Recursive paragraph walk over a laid-out block list (skips
/// vertically-merged continuation cells, whose content is a clone of
/// the merge origin's).
pub fn for_each_paragraph_in_blocks<'a>(
    blocks: &'a [LayoutBlock],
    f: &mut impl FnMut(&'a ParagraphBox),
) {
    for b in blocks {
        match b {
            LayoutBlock::Paragraph(p) => f(p),
            LayoutBlock::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                            continue;
                        }
                        for_each_paragraph_in_blocks(&cell.content, f);
                    }
                }
            }
        }
    }
}

/// Mutable twin of [`for_each_paragraph_in_blocks`].
pub fn for_each_paragraph_in_blocks_mut(
    blocks: &mut [LayoutBlock],
    f: &mut impl FnMut(&mut ParagraphBox),
) {
    for b in blocks {
        match b {
            LayoutBlock::Paragraph(p) => f(p),
            LayoutBlock::Table(t) => {
                for row in &mut t.rows {
                    for cell in &mut row.cells {
                        if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                            continue;
                        }
                        for_each_paragraph_in_blocks_mut(&mut cell.content, f);
                    }
                }
            }
        }
    }
}
