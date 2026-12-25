//! Structure-aware `bridge::Command` sequence generator for `rpc_command`
//! (D5.5, issue #90).
//!
//! `bridge::Command` derives `arbitrary::Arbitrary` behind bridge's
//! optional `arbitrary` feature (off by default; enabled here — see
//! `fuzz/Cargo.toml`), so blind `Command::arbitrary(u)` already gives full,
//! structurally-valid coverage of the whole ~100-variant wire enum,
//! including the recursive `Recover { log_tail: Vec<Command>, .. }` shape.
//! That alone is "structure-aware" in the sense the issue asks for, but on
//! its own it mostly produces commands addressing wildly out-of-bounds
//! positions (a `BlockPath` built from raw bytes almost never happens to
//! land inside a one-paragraph seed document), so most of a blind-only
//! sequence would just exercise the same "reject out of range" edges.
//! `gen_command_sequence` mixes it roughly 50/50 with a curated generator
//! (`gen_targeted_command`) that builds commands addressing small, usually
//! in-bounds positions across the issue's named categories — insert /
//! delete / format / table / section / story — so the fuzzer spends real
//! time past the first bounds check, while the blind half keeps hammering
//! the reject paths and the wire schema's full breadth.
//!
//! **Issue #177 — generator coverage audit.** A curated subset drifts out
//! of sync with the enum as new variants land (`SetTableProperties` /
//! `InsertTextBox` / `MoveImage` all shipped blind-only). `classify_variant`
//! near the bottom of this file is a compile-time exhaustiveness check —
//! see its doc comment — plus a per-variant coverage tracker
//! (`reset_coverage` / `coverage_snapshot`) the smoke driver reports after
//! the `rpc_command` target runs.
//!
//! **Issue #229 — regression seeds robust to generator layout changes.**
//! The `repro_186_*` / `repro_187_*` corpus seeds used to be raw bytes
//! tuned to survive whichever arms of `gen_targeted_command` happened to
//! fire first in the committed byte sequence; #206 grew an unrelated arm's
//! (`MoveImage` / `SetImageWrap`) byte footprint and silently broke that
//! tuning. [`Scenario`] (near `gen_targeted_command`, below) replaces it
//! with a named, fixed-prefix fast path plus an explicit builder
//! (`Scenario::seed_bytes`); regenerate the committed seeds with
//! `cargo run --manifest-path fuzz/Cargo.toml --example regen-seeds` after
//! touching `gen_seed_text`, `gen_command_sequence`'s bucket dispatch, or
//! the scenario fast path itself — `committed_seed_bytes_match_scenario_builder`
//! (in `tests`, below) fails loudly if the committed bytes go stale.

use arbitrary::{Arbitrary, Unstructured};
use bridge::{
    Alignment, BlockPath, BridgeBorderStroke, BridgeBorderStyle, BridgeCellBorders, BridgeColumn,
    BridgeDropCap, BridgePageMargins, BridgeParaPropertiesPatch, BridgeStyleProperties,
    BridgeTabKind, BridgeTabStop, ChartData, ChartSeriesData, Command, Direction, DocumentPlace,
    FieldKind, HeaderFooterArea, ImageBlob, ImageFit, ImageWrapMode, InsertSide,
    LineNumberingPatch, ListKind, LogicalPos, LogicalRange, MoveDirection, PageBordersPatch,
    PageOrientation, PaperSize, PictureFraming, PictureOffset, PictureSize, SectionBreakKind,
    SelectionModifier, ShapeInsets, ShapeLookPatch, ShapePreset, TablePropertiesPatch,
    TextAttrsPatch, TextBoxHop, UnderlineStyle,
};
use std::cell::RefCell;
use std::collections::BTreeMap;

// No `sanitize` pass any more. The #90 sweep originally needed one for two
// classes of workaround, both of which are now enforced by the engine
// itself and therefore MUST reach `Engine::apply_sync` unfiltered:
//
// - `Command::InsertTable { rows, cols }` was clamped to 40 × 40 because
//   `DocumentTree::insert_table` allocated `rows × cols` cells from the raw
//   wire `u32`s and a single command could abort the process (issue #114).
//   The engine now rejects anything past Word's 63-column / 32 767-row
//   limits (and a cell-count cap) with a typed `Event::Error` BEFORE
//   allocating, so the blind `Arbitrary` half is free to hammer the full
//   `u32` range — that is exactly the regression this target must catch.
// - `InsertComment` / `ReplyToComment` / `Recover` were replaced by `Ping`
//   (and an empty `SetReviewIdentity.date` patched) because they reached
//   `js_sys::Date` directly, which panics off-wasm (issue #118). Every
//   timestamp now goes through one native-safe clock, so the comment and
//   recovery paths are in the sweep.

/// A short, bounded seed string for `DocumentTree::from_text` — plain text
/// only (no XML), so this stays independent of `docx_gen`'s schema-shaped
/// generator. Draws from a small pool covering LTR, RTL (Arabic), a
/// combining mark, and an empty string, so the seed document itself
/// already varies script/bidi/length before any `Command` runs.
pub fn gen_seed_text(u: &mut Unstructured) -> String {
    const POOL: &[&str] = &[
        "",
        "hello world",
        "a",
        "السلام عليكم ورحمة الله",
        "line one\u{2028}line two",
        "e\u{0301}\u{0301}\u{0301}", // combining marks stacked on one base
        "0123456789",
        "🙂🙂 emoji run",
    ];
    match u.choose(POOL) {
        Ok(s) => (*s).to_string(),
        Err(_) => "seed".to_string(),
    }
}

fn small(u: &mut Unstructured, max: u32) -> u32 {
    u.int_in_range(0..=max).unwrap_or(0)
}

fn small_f32(u: &mut Unstructured, max: i32) -> f32 {
    u.int_in_range(-max..=max).unwrap_or(0) as f32
}

/// A small-bounded signed `i64` — for EMU offsets (`MoveImage`,
/// `InsertTextBox`), which are 914_400-per-inch and would otherwise need
/// a much larger range than `small_f32`'s `i32` round trip comfortably
/// covers.
fn small_i64(u: &mut Unstructured, max: i64) -> i64 {
    u.int_in_range(-max..=max).unwrap_or(0)
}

/// Issue #459 - the values the 22 in drawing bound
/// (`engine::MAX_DRAWING_EMU`) pivots on, for an integer EMU command field:
/// the `i64` extremes, zero and +-1, the bound and one past it on each
/// side. The command path must refuse every one that is outside (extent
/// `1..=bound`, offset `-bound..=bound`) with `OutOfRange` and leave the
/// document alone, and a value inside must never push a picture past it.
fn hostile_emu(u: &mut Unstructured) -> i64 {
    const BOUND: i64 = engine::MAX_DRAWING_EMU;
    const EDGES: [i64; 14] = [
        i64::MAX,
        i64::MAX - 1,
        i64::MIN,
        i64::MIN + 1,
        0,
        1,
        -1,
        BOUND,
        BOUND + 1,
        BOUND - 1,
        -BOUND,
        -BOUND - 1,
        -BOUND + 1,
        i32::MAX as i64,
    ];
    u.choose(&EDGES).copied().unwrap_or(0)
}

/// An EMU extent / offset: usually a small bounded value (`small`), a
/// quarter of the time one of [`hostile_emu`]'s edges (issue #459).
fn emu_or_hostile(u: &mut Unstructured, small: i64) -> i64 {
    if u.ratio(1, 4).unwrap_or(false) {
        hostile_emu(u)
    } else {
        small_i64(u, small)
    }
}

/// Issue #501 - the sizes Word's 1..=1638 pt bound
/// (`engine::MAX_FONT_SIZE_PT`) pivots on, for a font-size command field:
/// zero, below / at / past each edge, the #499 trigger (`1.0951575e33`),
/// `f32::MAX` and a negative. The command path must refuse every one that
/// is outside with `OutOfRange` and leave the document alone, and a value
/// inside must never leave a run past the bound.
fn hostile_font_size(u: &mut Unstructured) -> f32 {
    const EDGES: [f32; 13] = [
        0.0,
        0.5,
        0.999,
        1.0,
        1.5,
        1637.5,
        1638.0,
        1638.5,
        1639.0,
        1e33,
        1.0951575e33,
        f32::MAX,
        -1.0,
    ];
    u.choose(&EDGES).copied().unwrap_or(0.0)
}

/// A font size: usually a small ordinary one (`1..=97`), a quarter of the
/// time one of [`hostile_font_size`]'s edges (issue #501).
fn font_size_or_hostile(u: &mut Unstructured) -> f32 {
    if u.ratio(1, 4).unwrap_or(false) {
        hostile_font_size(u)
    } else {
        small(u, 96) as f32 + 1.0
    }
}

/// Issue #503 - the values Word's 22 in bound (`engine::MAX_POINT_FIELD_PT`,
/// 1584 pt) pivots on, for a page / paragraph point command field: zero,
/// +-1, one under / at / one over the bound on each side, the #499-style
/// `1.0951575e33`, `f32::MAX` / `MIN`. The command path must refuse every
/// one that is outside its field's range with `OutOfRange` and leave the
/// document alone; a value inside must never leave a field past the bound.
fn hostile_points(u: &mut Unstructured) -> f32 {
    const EDGES: [f32; 16] = [
        0.0,
        1.0,
        -1.0,
        1583.0,
        1584.0,
        1584.5,
        1585.0,
        -1583.0,
        -1584.0,
        -1585.0,
        1e33,
        -1e33,
        1.0951575e33,
        f32::MAX,
        f32::MIN,
        7.2,
    ];
    u.choose(&EDGES).copied().unwrap_or(0.0)
}

/// A signed point value (indent, tab position): usually ordinary
/// (`+-max`), a quarter of the time one of [`hostile_points`]'s edges.
fn points_or_hostile(u: &mut Unstructured, max: i32) -> f32 {
    if u.ratio(1, 4).unwrap_or(false) {
        hostile_points(u)
    } else {
        small_f32(u, max)
    }
}

/// An unsigned point value (margin, gutter): usually `0..=max`, a quarter
/// of the time one of [`hostile_points`]'s edges.
fn unsigned_points_or_hostile(u: &mut Unstructured, max: u32) -> f32 {
    if u.ratio(1, 4).unwrap_or(false) {
        hostile_points(u)
    } else {
        small(u, max) as f32
    }
}

/// Issue #503 (residue) - a border stroke width in eighths of a point:
/// usually a width Word's dialogs offer (`2..=48`), a third of the time one
/// of the edges of the `2..=96` it draws (0, 1, 2, 3, 48, 95, 96, 97, 192,
/// 4000, 8191, `u16::MAX`). A drawn line outside the range must be refused
/// `OutOfRange` (a `None` stroke may also be 0) and leave the document
/// alone; one inside must never leave a stroke past the bound.
fn border_size_or_hostile(u: &mut Unstructured) -> u16 {
    const EDGES: [u16; 12] = [0, 1, 2, 3, 48, 95, 96, 97, 192, 4000, 8191, u16::MAX];
    if u.ratio(1, 3).unwrap_or(false) {
        u.choose(&EDGES).copied().unwrap_or(4)
    } else {
        (small(u, 46) as u16) + 2
    }
}

fn border_stroke(u: &mut Unstructured) -> Option<BridgeBorderStroke> {
    if u.ratio(1, 4).unwrap_or(false) {
        return None;
    }
    Some(BridgeBorderStroke {
        style: BridgeBorderStyle::arbitrary(u).ok()?,
        size_eighth_pt: border_size_or_hostile(u),
        color: None,
        /* Word's 0..=31, and one past it (issue #824). */
        space_pt: u
            .choose(&[None, Some(0), Some(1), Some(31), Some(32)])
            .copied()
            .unwrap_or_default(),
        shadow: u
            .choose(&[None, Some(false), Some(true)])
            .copied()
            .unwrap_or_default(),
    })
}

/// Five edges, each absent or a stroke of [`border_size_or_hostile`] width.
fn hostile_borders(u: &mut Unstructured) -> BridgeCellBorders {
    BridgeCellBorders {
        top: border_stroke(u),
        left: border_stroke(u),
        bottom: border_stroke(u),
        right: border_stroke(u),
        tl2br: border_stroke(u),
        tr2bl: border_stroke(u),
        between: border_stroke(u),
    }
}

/// A line-spacing multiplier: usually `0, 0.5, .. 2`, a quarter of the
/// time an edge of Word's `0.06 ..= 132` Multiple range (or the `<= 0`
/// clear sentinel).
fn multiplier_or_hostile(u: &mut Unstructured) -> f32 {
    const EDGES: [f32; 11] = [
        0.0,
        -1.0,
        0.01,
        0.059,
        0.06,
        132.0,
        132.5,
        133.0,
        1e33,
        f32::MAX,
        f32::MIN,
    ];
    if u.ratio(1, 4).unwrap_or(false) {
        u.choose(&EDGES).copied().unwrap_or(0.0)
    } else {
        (small(u, 4) as f32) * 0.5
    }
}

fn pos(u: &mut Unstructured) -> LogicalPos {
    LogicalPos {
        path: BlockPath::top(small(u, 3)),
        offset: small(u, 40),
    }
}

fn range(u: &mut Unstructured) -> LogicalRange {
    let a = pos(u);
    let b = pos(u);
    LogicalRange { start: a, end: b }
}

fn text(u: &mut Unstructured) -> String {
    const POOL: &[char] = &['a', 'b', ' ', '\n', 'س', 'ل', '1', '\u{0301}'];
    let len = small(u, 12) as usize;
    let mut s = String::with_capacity(len);
    for _ in 0..len {
        let Ok(c) = u.choose(POOL) else { break };
        s.push(*c);
    }
    s
}

/// Issue #229 — reserved marker consumed by [`gen_command_sequence`]'s
/// scenario fast path (see [`Scenario`]). Any fixed byte works; the only
/// requirement is that `Scenario::peek` can recognize it before deciding
/// to consume it, so a normal (non-scenario) byte stream is never
/// misinterpreted except on the astronomically rare draw that happens to
/// match both this byte and a valid scenario index.
const SCENARIO_SENTINEL: u8 = 0xFE;

/// Issue #229 (extended by #261) — every committed regression seed under
/// `fuzz/corpus/rpc_command/` is a [`Scenario`], never hand-tuned raw
/// bytes. The original #186/#187 seeds (`repro_186_nan_zoom`,
/// `repro_186_nan_device_scale`, `repro_187_bad_render_date`) used to be
/// raw bytes hand-tuned to survive `gen_command_sequence`'s generic bucket
/// dispatch plus however many of `gen_targeted_command`'s OTHER arms fired
/// first. #206 grew `MoveImage`/`SetImageWrap`'s byte footprint (the new
/// `story: Vec<TextBoxHop>` field) — a change to a completely unrelated
/// arm — which shifted every `Unstructured` read downstream of any command
/// those arms happened to generate earlier in a committed sequence, so the
/// seeds silently stopped reaching their scenario. Nothing caught it: the
/// seeds were raw bytes, not derived from anything that would have flagged
/// the drift. #261 found the same fragility in the older #115/#116/#117
/// seeds (`repro_115_*`, `repro_116_1`, `repro_117_*`) and converted them
/// the same way, extending `Scenario` from one `Command` to an ordered
/// `Vec<Command>` (several of those regressions only reproduce as a short
/// sequence — insert multi-byte text then address it, create a table then
/// merge past its shape, select then undo the very edit selected).
///
/// `Scenario` replaces "hope the raw bytes still parse the same way" with
/// an explicit, named encoding that does not depend on any generic arm at
/// all: [`gen_command_sequence`] peeks its next two bytes for
/// `[SCENARIO_SENTINEL, scenario_index]` **first, every iteration**,
/// before its percentage-bucket dispatch runs, and — only on a match —
/// splices in [`Scenario::build`]'s commands, which take no `Unstructured`
/// input whatsoever, so no other arm's byte-consumption change (nor the
/// seed text pool's) can ever perturb them again.
///
/// **New regression seeds must be [`Scenario`] variants, never hand-tuned
/// raw bytes** — add the variant, regenerate, extend
/// `committed_seed_bytes_match_scenario_builder`. Regenerate the committed
/// seeds after touching this mechanism (or the upstream decoding contract
/// it rides on — `gen_seed_text`'s pool selection, `gen_command_sequence`'s
/// bucket dispatch) with:
///
/// ```text
/// cargo run --manifest-path fuzz/Cargo.toml --example regen-seeds
/// ```
///
/// `committed_seed_bytes_match_scenario_builder` (below, in `tests`) pins
/// the committed files to `Scenario::seed_bytes()`'s output, so a change
/// that moves the upstream contract fails LOUDLY — a byte-diff assertion —
/// instead of silently, which is exactly what happened for #229. The fix
/// is the one command above.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scenario {
    /// Issue #186 — `SetZoom { scale: NaN }`.
    NanZoom,
    /// Issue #186 — `SetDeviceScale { scale: NaN }`.
    NanDeviceScale,
    /// Issue #187 — `SetRenderDate` with the exact out-of-range `month`
    /// the original fuzz run sent (`960_639_140`).
    BadRenderDate,
    /// Issue #115 / #261 — `DeleteRange` whose ends land inside a
    /// multi-byte UTF-8 scalar (Arabic BEH, ×3). Was
    /// `repro_115_1`'s raw-byte reproducer.
    TextRangeCharBoundaryDeleteRange,
    /// Issue #115 / #261 — `ReplaceRange` landing inside a combining
    /// mark. Was `repro_115_2`.
    TextRangeCharBoundaryReplaceRange,
    /// Issue #115 / #261 — `SplitParagraph` landing inside an emoji
    /// scalar. Was `repro_115_3`.
    TextRangeCharBoundarySplitParagraph,
    /// Issue #115 / #261 — `ApplyFormatting { range: Some(_) }` landing
    /// inside a multi-byte scalar. Was `repro_115_4`.
    TextRangeCharBoundaryApplyFormatting,
    /// Issue #115 / #261 — the INTERACTIVE `InsertText { at: Some(_) }`
    /// path (`clamp_pos`, not `resolve_edit_pos`) landing inside a
    /// multi-byte scalar. Was `repro_115_5`.
    TextRangeCharBoundaryInsertText,
    /// Issue #115 / #261 — an IME composition anchored mid-scalar
    /// (`BeginComposition` stores `at` verbatim; the snap only happens
    /// at commit time). Was `repro_115_composition_overlay`.
    TextRangeCharBoundaryCompositionCommit,
    /// Issue #116 / #261 — `MergeCells` addressing a row/column rectangle
    /// past the table's actual shape. Was `repro_116_1`.
    TableMergeCellsOutOfRange,
    /// Issue #117 / #261 — `SetSelection` with a wildly out-of-range
    /// range/caret (including a path naming a block that doesn't exist).
    /// Was `repro_117_1`.
    SelectionClampOutOfRange,
    /// Issue #117 / #261 — a valid selection at the end of the document,
    /// then `Undo` reverts the very edit it addressed — the selection
    /// must be re-clamped before the post-undo repaint, not left
    /// dangling for a later command to "self-heal". Was
    /// `repro_117_undo_repaint_error`.
    SelectionClampAfterUndo,
    /// Issue #422 — the smoke-sweep input (#3875) that drove the driver to
    /// 46.5 GB: an inline image inserted at its "original" 640 730 085 px
    /// width stretches its run, and a wavy (then dotted, dashed) underline
    /// over it tiled one display-list fill per ~2 px. Now one stroke.
    PatternedUnderlineGiantImage,
    /// Issue #471 - a `MergeCells` rectangle that only partly covers an
    /// existing merge (refused), then one that encloses it (absorbed):
    /// every row's span sum must stay equal to the grid width.
    TableMergeCrossesMerge,
    /// Issue #499 - the smoke-sweep input (#3196) that never returned: a
    /// paragraph set at a 1e33 pt font keeps the paginator's running
    /// height above any cull target, so `MoveCaret { Left, extend }` from
    /// a table past the band raised the target forever. Now one full
    /// layout noted `NavExpansionStalled`. Issue #501 - the size itself is
    /// refused at the door (`ApplyFormatting` past 1638 pt answers
    /// `OutOfRange`, nothing applied), so this sequence now pins that
    /// refusal and the rest of the flow on an unformatted document; the
    /// stall itself is reproduced by `lazy_nav`'s fuzz-native tests, which
    /// write the size into the model.
    NavExpansionStalled,
    /// Issue #512 - 24 nightly findings (#493 .. #549): `InsertField` at a
    /// block index at or beyond the end of the document (22, 7 364 864,
    /// 3 909 091 511) with `offset: u32::MAX` panicked `attempt to add with
    /// overflow` in `do_insert_field` (`at.offset + cached.len()` on the raw
    /// wire value). The position now goes through `resolve_edit_pos`: a
    /// missing block is refused `NotInParagraph`, a huge offset in a real
    /// paragraph snaps to its end. The same sequence pins the siblings the
    /// audit found: `InsertSectionBreak` bumping a `u32::MAX` block index,
    /// and `InsertFootnote` adding to a `u32::MAX` offset.
    InsertFieldOffsetMax,
    /// Issue #592 - the nightly `rpc_command` finding (33 raw bytes,
    /// `PasteHtml { html: "\u{4c8}http&/ZZZZZseaA\u{113}" }`): `decode_entities`
    /// sliced the entity window `rest[..12]` by BYTE index, which panics
    /// when byte 12 falls inside a multi-byte character - a trap in the
    /// shipped wasm (`panic = "abort"`). The window is now searched
    /// byte-wise. The same sequence pins the realistic shapes (`&amp;`
    /// and a bare `&` before Arabic text) and the audit's sibling
    /// (`parse_css_color` slicing a 3-byte hex colour holding an e-acute).
    PasteHtmlEntityBeforeMultibyte,
    /// Issue #599 - `&nbsp;` in pasted HTML decoded to an ASCII space that
    /// `collapse_ws` then merged, so a run of them (Word's indentation, a
    /// browser's `a&nbsp;&nbsp;&nbsp;b`) became one space and a paragraph /
    /// cell holding only `&nbsp;` was dropped or emptied. It is U+00A0 now,
    /// kept by the collapse. The sequence pastes the shapes - a run, Word's
    /// indented paragraph + blank `<o:p>&nbsp;</o:p>` line, an `&nbsp;`
    /// table cell, the numeric spellings - and the test counts every
    /// character that landed.
    PasteHtmlNbsp,
    /// Issue #374 - the nightly `timeout-*` reproducers of 2026-10-09
    /// (#374 itself, #402-#405, #411), decoded with that day's generator:
    /// paragraph-range commands (`ApplyStyle`, `SetTabStops`,
    /// `SetLineSpacing`, `ChangeListLevel`) whose block indices came off
    /// the wire near `u32::MAX`, in the body and in a header / footer
    /// story. Each looped over every index between its ends - four billion
    /// missing paragraphs (#422 clipped them, #509's `range_targets` and
    /// #374's `existing_siblings` keep every sibling loop clipped).
    RangeCommandsHugeBlockIndex,
    /// Issues #378 / #652 - nesting past the model's bound by command: an
    /// HTML paste of a table tower 2 000 deep (never-closed rows / cells,
    /// ~23 bytes a level: one recursion per level before the HTML door
    /// capped it), then `InsertTable` 40 times into the innermost cell
    /// (grids to the layout depth, refused after). The document keeps
    /// `engine::MAX_TABLE_NESTING` throughout.
    NestTablesPastTheBound,
}

impl Scenario {
    /// Every scenario, in the fixed order [`Scenario::index`] encodes.
    pub const ALL: [Scenario; 20] = [
        Scenario::NanZoom,
        Scenario::NanDeviceScale,
        Scenario::BadRenderDate,
        Scenario::TextRangeCharBoundaryDeleteRange,
        Scenario::TextRangeCharBoundaryReplaceRange,
        Scenario::TextRangeCharBoundarySplitParagraph,
        Scenario::TextRangeCharBoundaryApplyFormatting,
        Scenario::TextRangeCharBoundaryInsertText,
        Scenario::TextRangeCharBoundaryCompositionCommit,
        Scenario::TableMergeCellsOutOfRange,
        Scenario::SelectionClampOutOfRange,
        Scenario::SelectionClampAfterUndo,
        // Issue #422 — appended: an index is a position in this array, so
        // new scenarios go last and every committed seed stays valid.
        Scenario::PatternedUnderlineGiantImage,
        // Issue #471 - appended, same rule.
        Scenario::TableMergeCrossesMerge,
        // Issue #499 - appended, same rule.
        Scenario::NavExpansionStalled,
        // Issue #512 - appended, same rule.
        Scenario::InsertFieldOffsetMax,
        // Issue #592 - appended, same rule.
        Scenario::PasteHtmlEntityBeforeMultibyte,
        // Issue #599 - appended, same rule.
        Scenario::PasteHtmlNbsp,
        // Issue #374 - appended, same rule.
        Scenario::RangeCommandsHugeBlockIndex,
        // Issues #378 / #652 - appended, same rule.
        Scenario::NestTablesPastTheBound,
    ];

    /// The committed corpus file this scenario's seed lives at, relative
    /// to `fuzz/corpus/rpc_command/`.
    pub fn corpus_file(self) -> &'static str {
        match self {
            Scenario::NanZoom => "repro_186_nan_zoom",
            Scenario::NanDeviceScale => "repro_186_nan_device_scale",
            Scenario::BadRenderDate => "repro_187_bad_render_date",
            Scenario::TextRangeCharBoundaryDeleteRange => "repro_115_1",
            Scenario::TextRangeCharBoundaryReplaceRange => "repro_115_2",
            Scenario::TextRangeCharBoundarySplitParagraph => "repro_115_3",
            Scenario::TextRangeCharBoundaryApplyFormatting => "repro_115_4",
            Scenario::TextRangeCharBoundaryInsertText => "repro_115_5",
            Scenario::TextRangeCharBoundaryCompositionCommit => "repro_115_composition_overlay",
            Scenario::TableMergeCellsOutOfRange => "repro_116_1",
            Scenario::SelectionClampOutOfRange => "repro_117_1",
            Scenario::SelectionClampAfterUndo => "repro_117_undo_repaint_error",
            Scenario::PatternedUnderlineGiantImage => "repro_422_patterned_underline_giant_image",
            Scenario::TableMergeCrossesMerge => "repro_471_merge_crosses_merge",
            Scenario::NavExpansionStalled => "repro_499_nav_expansion_stalled",
            Scenario::InsertFieldOffsetMax => "repro_512_insert_field_offset_max",
            Scenario::PasteHtmlEntityBeforeMultibyte => "repro_592_paste_html_entity_multibyte",
            Scenario::PasteHtmlNbsp => "repro_599_paste_html_nbsp",
            Scenario::RangeCommandsHugeBlockIndex => "repro_374_range_commands_huge_block_index",
            Scenario::NestTablesPastTheBound => "repro_378_nest_tables_past_the_bound",
        }
    }

    /// This scenario's position in [`Scenario::ALL`] — the byte
    /// `seed_bytes` / `peek` use to select it.
    fn index(self) -> u8 {
        Self::ALL
            .iter()
            .position(|s| *s == self)
            .expect("every Scenario appears in ALL") as u8
    }

    /// Issue #115/#261 scenario setup — reset the document to a single
    /// paragraph of `text` AND clear the live selection to `None` (the
    /// `Command::RenderPage` / Phase-1 contract — see `render_page`'s doc
    /// comment). Several commands below (`SplitParagraph`, the
    /// interactive `InsertText { at: Some(_) }`, `BeginComposition` /
    /// `EndComposition`) consult their own explicit position argument
    /// ONLY when no selection exists; `Engine::new_headless` otherwise
    /// always seeds one (fresh-document caret at the top), which would
    /// silently redirect the edit to the LIVE caret instead of the
    /// mid-scalar offset each scenario means to exercise. A plain
    /// `Command::InsertText { at: None, .. }` does NOT clear the
    /// selection this way — it just moves it — so it cannot substitute
    /// here (verified: it was this file's first draft, and every
    /// selection-dependent scenario below failed until switched to this).
    /// `font_id` must match the bundled font `Engine::new_headless` loads
    /// ("fuzz-latin") so the render this triggers has something to shape
    /// with.
    fn seed_text_no_selection(text: &str) -> Command {
        Command::RenderPage {
            text: text.to_string(),
            font_id: "fuzz-latin".to_string(),
            base_direction: "ltr".to_string(),
            px_size: 16.0,
            line_height: 26.0,
            align: "start".to_string(),
            device_pixel_ratio: None,
        }
    }

    /// The ordered `Command` sequence this scenario builds. Deliberately
    /// takes no `Unstructured` input — nothing left for another arm's
    /// byte-consumption change to perturb. Issue #261 widened this from a
    /// single `Command` to a `Vec<Command>`: several of the #115/#116/#117
    /// regressions only reproduce as a short SEQUENCE (insert the
    /// multi-byte text, THEN address it; create a table, THEN merge past
    /// its shape; select, THEN undo the edit the selection addressed) —
    /// see [`gen_command_sequence`]'s scenario fast path, which splices in
    /// every command this returns before resuming the generic dispatch.
    ///
    /// The #115 scenarios below insert their own seed text via an
    /// explicit `Command::InsertText` rather than steering
    /// `gen_seed_text`'s pool — a scenario must stay immune to EVERY
    /// upstream generator's byte layout, seed text included, not just the
    /// command dispatch #229 originally fixed.
    fn build(self) -> Vec<Command> {
        match self {
            Scenario::NanZoom => vec![Command::SetZoom { scale: f32::NAN }],
            Scenario::NanDeviceScale => vec![Command::SetDeviceScale { scale: f32::NAN }],
            // The exact #187 repro payload — `validate_render_date` rejects
            // this `month` regardless of the other fields.
            Scenario::BadRenderDate => vec![Command::SetRenderDate {
                year: 2026,
                month: 960_639_140,
                day: 1,
                hour: None,
                minute: None,
                second: None,
                utc_offset: None,
            }],
            Scenario::TextRangeCharBoundaryDeleteRange => vec![
                // "ببب" — 3 Arabic BEH letters, 2 bytes each (char
                // boundaries at 0/2/4/6). Offsets 1 and 5 both land
                // strictly inside a scalar — the exact `is_char_boundary`
                // panic shape #115 fixed.
                Command::InsertText {
                    at: None,
                    text: "ببب".to_string(),
                },
                Command::DeleteRange {
                    range: LogicalRange {
                        start: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 1,
                        },
                        end: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 5,
                        },
                    },
                },
            ],
            Scenario::TextRangeCharBoundaryReplaceRange => vec![
                // A base letter plus 3 stacked combining marks (the exact
                // shape `gen_seed_text`'s own pool uses for this bug
                // class). Boundaries 0/1/3/5/7; offsets 2 and 6 land
                // inside a mark.
                Command::InsertText {
                    at: None,
                    text: "e\u{0301}\u{0301}\u{0301}".to_string(),
                },
                Command::ReplaceRange {
                    range: LogicalRange {
                        start: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 2,
                        },
                        end: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 6,
                        },
                    },
                    text: "Z".to_string(),
                },
            ],
            Scenario::TextRangeCharBoundarySplitParagraph => vec![
                // Two emoji, 4 bytes each (boundaries 0/4/8); offset 2
                // lands inside the first scalar. `do_split_paragraph`
                // only consults its `at` argument when there is no live
                // selection — see `seed_text_no_selection`.
                Self::seed_text_no_selection("\u{1F642}\u{1F642}"),
                Command::SplitParagraph {
                    at: Some(LogicalPos {
                        path: BlockPath::top(0),
                        offset: 2,
                    }),
                },
            ],
            Scenario::TextRangeCharBoundaryApplyFormatting => vec![
                // No live selection ⇒ `apply_formatting`'s tail reports
                // `FormattingChanged { range, .. }` with the FLOORED
                // range visible in the event (with a selection it
                // reports the unrelated `SelectionChanged` instead —
                // see `seed_text_no_selection`).
                Self::seed_text_no_selection("بببب"),
                Command::ApplyFormatting {
                    range: Some(LogicalRange {
                        start: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 1,
                        },
                        end: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 7,
                        },
                    }),
                    attrs: TextAttrsPatch {
                        bold: Some(true),
                        italic: None,
                        underline: None,
                        strike: None,
                        font_family: None,
                        font_size: None,
                        color: None,
                        bg_color: None,
                        script: None,
                        language: None,
                        caps: None,
                        small_caps: None,
                        font_slot: None,
                        effects: None,
                    },
                },
            ],
            Scenario::TextRangeCharBoundaryInsertText => vec![
                // No live selection ⇒ the interactive `InsertText`'s
                // `at` argument actually seeds the edit position (with a
                // selection it is discarded in favor of the live caret —
                // see `seed_text_no_selection`). This exercises
                // `clamp_pos`, not `resolve_edit_pos` — a distinct #115
                // code path from the explicit-range commands above.
                Self::seed_text_no_selection("بببب"),
                Command::InsertText {
                    at: Some(LogicalPos {
                        path: BlockPath::top(0),
                        offset: 3,
                    }),
                    text: "X".to_string(),
                },
            ],
            Scenario::TextRangeCharBoundaryCompositionCommit => vec![
                // No live selection ⇒ the eventual commit's
                // `do_insert_text_interactive` call actually seeds from
                // the composition's OWN anchor instead of discarding it
                // for a live caret — see `seed_text_no_selection`.
                // `BeginComposition` stores `at` VERBATIM (issue #64) —
                // the char-boundary snap only happens at commit time,
                // through `do_insert_text_interactive`'s `clamp_pos`.
                // Composing at a mid-scalar anchor and committing is
                // `repro_115_composition_overlay`'s shape: the IME
                // preview used to cut Arabic mid-scalar.
                Self::seed_text_no_selection("بببب"),
                Command::BeginComposition {
                    at: Some(LogicalPos {
                        path: BlockPath::top(0),
                        offset: 3,
                    }),
                },
                Command::UpdateComposition {
                    text: "Y".to_string(),
                    target_range: Some(LogicalRange {
                        start: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 3,
                        },
                        end: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 5,
                        },
                    }),
                },
                Command::EndComposition { commit: true },
            ],
            Scenario::TableMergeCellsOutOfRange => vec![
                Command::InsertTable {
                    at: BlockPath::top(0),
                    rows: 1,
                    cols: 1,
                },
                // Every corner of a `MergeCells` rectangle must exist;
                // this table only has one. `resolve_table_target` must
                // reject it with a typed error, never index the table's
                // rows/cells out of bounds.
                Command::MergeCells {
                    table_path: BlockPath::top(0),
                    from_row: 5,
                    from_col: 5,
                    to_row: 9,
                    to_col: 9,
                },
            ],
            Scenario::SelectionClampOutOfRange => vec![
                Command::InsertText {
                    at: None,
                    text: "hello".to_string(),
                },
                // Wildly out-of-range offsets AND a path (`top(5)`)
                // naming a block that doesn't exist — `SetSelection`
                // must clamp both ends through `clamp_pos`, the same as
                // every other selection-mutating path.
                Command::SetSelection {
                    range: LogicalRange {
                        start: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 999_999,
                        },
                        end: LogicalPos {
                            path: BlockPath::top(5),
                            offset: 999_999,
                        },
                    },
                    caret: LogicalPos {
                        path: BlockPath::top(0),
                        offset: 999_999,
                    },
                },
            ],
            Scenario::SelectionClampAfterUndo => vec![
                Command::InsertText {
                    at: None,
                    text: "hello world".to_string(),
                },
                // A VALID selection at the end of the current document...
                Command::SetSelection {
                    range: LogicalRange {
                        start: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 11,
                        },
                        end: LogicalPos {
                            path: BlockPath::top(0),
                            offset: 11,
                        },
                    },
                    caret: LogicalPos {
                        path: BlockPath::top(0),
                        offset: 11,
                    },
                },
                // ...that `Undo` then invalidates by reverting the very
                // text it addressed — `repro_117_undo_repaint_error`'s
                // shape (a stale selection surviving a tree swap).
                Command::Undo,
            ],
            Scenario::PatternedUnderlineGiantImage => {
                let underline = |style| Command::ApplyFormatting {
                    range: None,
                    attrs: TextAttrsPatch {
                        bold: None,
                        italic: None,
                        underline: Some(style),
                        strike: None,
                        font_family: None,
                        font_size: None,
                        color: None,
                        bg_color: None,
                        script: None,
                        language: None,
                        caps: None,
                        small_caps: None,
                        font_slot: None,
                        effects: None,
                    },
                };
                vec![
                    Command::InsertText {
                        at: None,
                        text: "before image after".to_string(),
                    },
                    // The reproducer's exact image: 640 730 085 × 261 489 430
                    // px, kept at its original size.
                    Command::InsertImage {
                        at: Some(LogicalPos {
                            path: BlockPath::top(0),
                            offset: 7,
                        }),
                        image: ImageBlob {
                            bytes: vec![148, 164, 30],
                            mime: "\thS".to_string(),
                            width: 640_730_085,
                            height: 261_489_430,
                        },
                        fit: ImageFit::Original,
                        more: Vec::new(),
                        pasted: false,
                    },
                    Command::SelectAll,
                    underline(UnderlineStyle::Wavy),
                    underline(UnderlineStyle::Dotted),
                    underline(UnderlineStyle::Dashed),
                ]
            }
            Scenario::TableMergeCrossesMerge => {
                let merge = |from_row, from_col, to_row, to_col| Command::MergeCells {
                    table_path: BlockPath::top(0),
                    from_row,
                    from_col,
                    to_row,
                    to_col,
                };
                vec![
                    Command::InsertTable {
                        at: BlockPath::top(0),
                        rows: 3,
                        cols: 3,
                    },
                    // A: grid columns 0-1 of the top row.
                    merge(0, 0, 0, 1),
                    // Grid columns 1-2 over rows 0-1: holds A's second grid
                    // column but not its first - refused, nothing changes.
                    merge(0, 1, 1, 2),
                    // The whole table: A lies inside, so it is absorbed.
                    merge(0, 0, 2, 2),
                ]
            }
            Scenario::NavExpansionStalled => vec![
                Command::InsertText {
                    at: None,
                    text: "Huge".to_string(),
                },
                Command::SelectAll,
                // The reproducer's exact size.
                Command::ApplyFormatting {
                    range: None,
                    attrs: TextAttrsPatch {
                        bold: None,
                        italic: None,
                        underline: None,
                        strike: None,
                        font_family: None,
                        font_size: Some(1.095_157_5e33),
                        color: None,
                        bg_color: None,
                        script: None,
                        language: None,
                        caps: None,
                        small_caps: None,
                        font_slot: None,
                        effects: None,
                    },
                },
                // After the oversize paragraph: no band reaches the table.
                Command::InsertTable {
                    at: BlockPath::top(1),
                    rows: 5,
                    cols: 4,
                },
                Command::DeleteAtCaret {
                    forward: false,
                    by_word: true,
                },
                Command::MoveCaret {
                    direction: MoveDirection::Left,
                    extend: true,
                },
            ],
            Scenario::InsertFieldOffsetMax => {
                let at = |block: u32, offset: u32| LogicalPos {
                    path: BlockPath::top(block),
                    offset,
                };
                let field = |block, offset, kind| Command::InsertField {
                    at: Some(at(block, offset)),
                    kind,
                };
                vec![
                    Command::InsertText {
                        at: None,
                        text: "hello".to_string(),
                    },
                    // The findings' exact shape: a block index at / beyond the
                    // end of the document, `offset: u32::MAX`.
                    field(22, u32::MAX, FieldKind::Page),
                    field(7_364_864, u32::MAX, FieldKind::Date),
                    field(3_909_091_511, u32::MAX, FieldKind::Author),
                    // The audit's sibling: the caret after a section break
                    // bumped the raw block index.
                    Command::InsertSectionBreak {
                        at: Some(at(u32::MAX, u32::MAX)),
                        kind: SectionBreakKind::NextPage,
                    },
                    // A REAL paragraph with a huge offset snaps to its end.
                    field(0, u32::MAX, FieldKind::Page),
                    // And the note's `offset + 3` caret (this one enters the
                    // note's story, so it goes last).
                    Command::InsertFootnote {
                        at: Some(at(0, u32::MAX)),
                    },
                ]
            }
            Scenario::PasteHtmlEntityBeforeMultibyte => {
                let paste = |html: &str| Command::PasteHtml {
                    html: html.to_string(),
                    media: Vec::new(),
                };
                vec![
                    // The finding's exact string: from the `&`, byte index 12
                    // is the second byte of `U+0113`.
                    paste("\u{4c8}http&/ZZZZZseaA\u{113}"),
                    // The realistic shapes: a legal entity, and a bare `&`,
                    // in front of Arabic text.
                    paste(
                        "<p>R&amp;\u{634}\u{631}\u{643}\u{629} \u{627}\u{644}\u{639}\u{631}\u{628}</p>",
                    ),
                    paste(
                        "<p>AT&T\u{634}\u{631}\u{643}\u{629} \u{627}\u{644}\u{639}\u{631}\u{628}</p>",
                    ),
                    // The audit's sibling: a 3-byte hex colour that holds a
                    // 2-byte scalar.
                    paste("<p><span style=\"color:#\u{e9}a\">x</span></p>"),
                ]
            }
            Scenario::PasteHtmlNbsp => {
                let paste = |html: &str| Command::PasteHtml {
                    html: html.to_string(),
                    media: Vec::new(),
                };
                vec![
                    // A run of three, between letters.
                    paste("<p>a&nbsp;&nbsp;&nbsp;b</p>"),
                    // Word's clipboard HTML: an indentation run of four,
                    // then a blank line spelled `<o:p>&nbsp;</o:p>`.
                    paste(
                        "<p class=MsoNormal><o:p>&nbsp;&nbsp;&nbsp;&nbsp;</o:p>indented</p>\
                         <p class=MsoNormal><o:p>&nbsp;</o:p></p>",
                    ),
                    // An empty-looking cell.
                    paste("<table><tr><td>&nbsp;</td><td>x</td></tr></table>"),
                    // The numeric spellings and the named one together.
                    paste("<p>&#160;&#xA0;&nbsp; z</p>"),
                ]
            }
            Scenario::RangeCommandsHugeBlockIndex => {
                let at = |steps: Vec<u32>, offset: u32| LogicalPos {
                    path: BlockPath {
                        steps: steps
                            .into_iter()
                            .map(|idx| bridge::PathStep::Block { idx })
                            .collect(),
                    },
                    offset,
                };
                let range = |start, end| LogicalRange { start, end };
                vec![
                    // #374's own input: the style range inside a footer.
                    Command::EnterHeaderFooter {
                        page: 0,
                        area: HeaderFooterArea::Footer,
                        slot: None,
                    },
                    Command::ApplyStyle {
                        range: Some(range(
                            at(vec![4_277_599_998], 875_770_417),
                            at(vec![252_643_897], 0),
                        )),
                        style_id: None,
                    },
                    Command::ExitHeaderFooter,
                    // #402 (timeout-4b0e507d): an empty start path.
                    Command::SetTabStops {
                        range: Some(range(
                            at(vec![], 1_533_932_274),
                            at(vec![65_535], 520_093_696),
                        )),
                        stops: vec![BridgeTabStop {
                            position_pt: 13.392_671,
                            kind: BridgeTabKind::Left,
                            leader: None,
                        }],
                    },
                    Command::SetLineSpacing {
                        range: Some(range(
                            at(vec![1_667_591_269], 1_535_799_145),
                            at(vec![0], 0),
                        )),
                        multiplier: 0.0,
                    },
                    // #405 (timeout-9b150e6e).
                    Command::ChangeListLevel {
                        range: Some(range(
                            at(vec![1_886_416_997], 3_621_246_935),
                            at(vec![1_702_063_730], 1_826_052_980),
                        )),
                        delta: 111,
                    },
                    // #404 (timeout-8deb2ef9): an end at `u32::MAX`.
                    Command::SetTabStops {
                        range: Some(range(
                            at(vec![2_122_219_108], 2_080_374_527),
                            at(vec![4_294_344_318], u32::MAX),
                        )),
                        stops: Vec::new(),
                    },
                    // #411 (a004c4360de0).
                    Command::ApplyStyle {
                        range: Some(range(
                            at(vec![134_744_072], 2_399_207_250),
                            at(vec![793_988_896], 3_093_530_771),
                        )),
                        style_id: None,
                    },
                    // #411 (c8514169): the same inside a header.
                    Command::EnterHeaderFooter {
                        page: 0,
                        area: HeaderFooterArea::Header,
                        slot: None,
                    },
                    Command::ChangeListLevel {
                        range: Some(range(
                            at(vec![1_465_341_783], 1_465_341_783),
                            at(vec![0], 0),
                        )),
                        delta: 0,
                    },
                ]
            }
            Scenario::NestTablesPastTheBound => {
                let tower = "<table><tr><td>".repeat(2_000) + "deep" + &"</table>".repeat(2_000);
                let mut cmds = vec![Command::PasteHtml {
                    html: tower,
                    media: Vec::new(),
                }];
                let mut steps = vec![bridge::PathStep::Block { idx: 1 }];
                for _ in 0..40 {
                    cmds.push(Command::InsertTable {
                        at: BlockPath {
                            steps: steps.clone(),
                        },
                        rows: 1,
                        cols: 1,
                    });
                    steps.push(bridge::PathStep::Cell { row: 0, col: 0 });
                    steps.push(bridge::PathStep::Block { idx: 1 });
                }
                cmds
            }
        }
    }

    /// Peek (never consume on a miss) whether `u`'s next two bytes select a
    /// scenario. [`gen_command_sequence`] checks this FIRST every
    /// iteration, before its generic percentage-bucket dispatch runs.
    fn peek(u: &Unstructured) -> Option<Scenario> {
        let bytes = u.peek_bytes(2)?;
        if bytes[0] != SCENARIO_SENTINEL {
            return None;
        }
        Self::ALL.get(bytes[1] as usize).copied()
    }

    /// The full corpus seed for this scenario, built through the real
    /// `gen_seed_text` / `gen_command_sequence` decoding contract instead
    /// of hand-picked raw bytes:
    /// - byte 0 selects `gen_seed_text`'s `POOL[0]` (an empty string —
    ///   every scenario either doesn't need seed text or supplies its own
    ///   via an explicit `Command::InsertText`, so the seed document's
    ///   initial text is irrelevant here);
    /// - bytes 1–2 are `[SCENARIO_SENTINEL, self.index()]`, checked by
    ///   `gen_command_sequence` before ANY generic arm runs (issue #261 —
    ///   previously this went through the bucket dispatch first, which
    ///   needed a 3rd prefix byte; checking it first removes even that
    ///   dependency).
    ///
    /// Exactly 3 bytes: `gen_command_sequence`'s `u.is_empty()` check then
    /// stops the sequence right after this scenario's commands are
    /// spliced in.
    pub fn seed_bytes(self) -> Vec<u8> {
        vec![0x00, SCENARIO_SENTINEL, self.index()]
    }
}

/// One curated, small-bounded command spanning the issue's named
/// categories: insert / delete / format / table / section / story.
///
/// Issue #229/#261 — [`gen_command_sequence`] checks [`Scenario::peek`]
/// before EVERY arm (this one included) gets a chance to run, so no
/// scenario fast path lives here any more (see `Scenario`'s doc comment).
fn gen_targeted_command(u: &mut Unstructured) -> Option<Command> {
    let variant = small(u, 26);
    Some(match variant {
        // ---- insert / delete -------------------------------------------------
        0 => Command::InsertText {
            at: if u.ratio(1, 2).unwrap_or(true) {
                None
            } else {
                Some(pos(u))
            },
            text: text(u),
        },
        1 => Command::DeleteRange { range: range(u) },
        2 => Command::DeleteAtCaret {
            forward: u.ratio(1, 2).unwrap_or(false),
            by_word: u.ratio(1, 2).unwrap_or(false),
        },
        3 => Command::ReplaceRange {
            range: range(u),
            text: text(u),
        },
        // Issue #64 — `at` is optional now; the curated arm keeps its
        // explicit position (and its exact byte consumption, so committed
        // corpus seeds still decode to the same scenarios). `None` — split
        // at the live caret — is reached via the blind `arbitrary()` half.
        4 => Command::SplitParagraph { at: Some(pos(u)) },
        // ---- format ------------------------------------------------------------
        5 => Command::ApplyFormatting {
            range: if u.ratio(1, 2).unwrap_or(true) {
                None
            } else {
                Some(range(u))
            },
            attrs: TextAttrsPatch {
                bold: Some(u.ratio(1, 2).unwrap_or(false)),
                italic: Some(u.ratio(1, 2).unwrap_or(false)),
                underline: Some(UnderlineStyle::Single),
                strike: None,
                font_family: None,
                font_size: Some(font_size_or_hostile(u)),
                color: None,
                bg_color: None,
                script: None,
                language: None,
                caps: None,
                small_caps: None,
                font_slot: None,
                effects: None,
            },
        },
        6 => Command::SetParagraphAlign {
            range: Some(range(u)),
            align: *u
                .choose(&[
                    Alignment::Start,
                    Alignment::End,
                    Alignment::Center,
                    Alignment::Justify,
                    Alignment::Left,
                    Alignment::Right,
                    Alignment::Distribute,
                    Alignment::MediumKashida,
                ])
                .ok()?,
        },
        7 => Command::SetParagraphDirection {
            range: Some(range(u)),
            direction: *u.choose(&[Direction::Ltr, Direction::Rtl]).ok()?,
        },
        8 => Command::ToggleList {
            range: Some(range(u)),
            kind: *u
                .choose(&[ListKind::Off, ListKind::Bullet, ListKind::Number])
                .ok()?,
        },
        9 => Command::SetLineSpacing {
            range: Some(range(u)),
            multiplier: multiplier_or_hostile(u),
        },
        10 => Command::SetParagraphIndent {
            range: Some(range(u)),
            start_pt: Some(points_or_hostile(u, 200)),
            end_pt: Some(points_or_hostile(u, 200)),
            first_line_pt: Some(points_or_hostile(u, 200)),
        },
        // ---- table --------------------------------------------------------------
        11 => Command::InsertTable {
            at: BlockPath::top(small(u, 3)),
            rows: small(u, 5) + 1,
            cols: small(u, 5) + 1,
        },
        12 => Command::InsertRow {
            table_path: BlockPath::top(small(u, 3)),
            row: small(u, 5),
            side: if u.ratio(1, 2).unwrap_or(true) {
                InsertSide::Before
            } else {
                InsertSide::After
            },
        },
        13 => Command::DeleteRow {
            table_path: BlockPath::top(small(u, 3)),
            row: small(u, 5),
        },
        14 => Command::MergeCells {
            table_path: BlockPath::top(small(u, 3)),
            from_row: small(u, 4),
            from_col: small(u, 4),
            to_row: small(u, 4),
            to_col: small(u, 4),
        },
        15 => Command::SetCellShading {
            table_path: BlockPath::top(small(u, 3)),
            row: small(u, 4),
            col: small(u, 4),
            color: None,
        },
        16 => Command::SetCellBorders {
            table_path: BlockPath::top(small(u, 3)),
            row: small(u, 4),
            col: small(u, 4),
            borders: BridgeCellBorders::default(),
        },
        // ---- section ------------------------------------------------------------
        17 => Command::InsertSectionBreak {
            at: Some(pos(u)),
            kind: *u
                .choose(&[
                    SectionBreakKind::NextPage,
                    SectionBreakKind::Continuous,
                    SectionBreakKind::EvenPage,
                    SectionBreakKind::OddPage,
                ])
                .ok()?,
        },
        18 => gen_columns_command(u),
        // ---- story (header/footer) -----------------------------------------------
        19 => Command::EnterHeaderFooter {
            page: small(u, 3),
            area: if u.ratio(1, 2).unwrap_or(true) {
                HeaderFooterArea::Header
            } else {
                HeaderFooterArea::Footer
            },
            /* Issue #708 — the journal's resolved band, half the time
            (hostile blocks clamp, any role resolves). */
            slot: u
                .ratio(1, 2)
                .unwrap_or(false)
                .then(|| bridge::HeaderFooterSlot {
                    section_block: small(u, 4),
                    role: match small(u, 3) {
                        0 => bridge::BridgeHfRole::Default,
                        1 => bridge::BridgeHfRole::First,
                        _ => bridge::BridgeHfRole::Even,
                    },
                }),
        },
        // ---- issue #177 audit: view / calendar / table / text-box / image ------
        // #186 / #187 — SetZoom / SetDeviceScale / SetRenderDate were
        // blind-only, so the exact scenarios those issues fixed (a NaN
        // scale, an out-of-range calendar field) only ever reached the
        // engine by luck of the blind `Command::arbitrary()` draw. Each
        // arm below deliberately picks a deliberately-invalid payload
        // about a quarter of the time so the curated half keeps stressing
        // the new command-boundary rejections, not just the "sane" path.
        20 => Command::SetZoom {
            scale: if u.ratio(1, 4).unwrap_or(false) {
                *u.choose(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY])
                    .ok()?
            } else {
                (small(u, 16) as f32) * 0.5 - 1.0
            },
        },
        21 => Command::SetDeviceScale {
            scale: if u.ratio(1, 4).unwrap_or(false) {
                *u.choose(&[f32::NAN, f32::INFINITY, f32::NEG_INFINITY])
                    .ok()?
            } else {
                (small(u, 20) as f32) * 0.5 - 2.0
            },
        },
        22 => Command::SetRenderDate {
            year: if u.ratio(1, 4).unwrap_or(false) {
                *u.choose(&[0, -1, 10_000, 999_999_999]).ok()?
            } else {
                small(u, 2) as i32 + 2024
            },
            month: if u.ratio(1, 4).unwrap_or(false) {
                // The #187 repro itself sent `month: 960_639_140`.
                *u.choose(&[0u32, 13, 255, 960_639_140]).ok()?
            } else {
                small(u, 11) + 1
            },
            day: if u.ratio(1, 4).unwrap_or(false) {
                *u.choose(&[0u32, 30, 31, 32, 400]).ok()?
            } else {
                small(u, 27) + 1
            },
            hour: if u.ratio(1, 2).unwrap_or(false) {
                Some(if u.ratio(1, 4).unwrap_or(false) {
                    *u.choose(&[24u32, 99, 255]).ok()?
                } else {
                    small(u, 23)
                })
            } else {
                None
            },
            minute: if u.ratio(1, 2).unwrap_or(false) {
                Some(if u.ratio(1, 4).unwrap_or(false) {
                    *u.choose(&[60u32, 99, 255]).ok()?
                } else {
                    small(u, 59)
                })
            } else {
                None
            },
            /* Issue #695 — the clock's seconds (after every older field,
            so the #187 seed's byte prefix still lands on its month). */
            second: if u.ratio(1, 2).unwrap_or(false) {
                Some(if u.ratio(1, 4).unwrap_or(false) {
                    *u.choose(&[60u32, 99, 255]).ok()?
                } else {
                    small(u, 59)
                })
            } else {
                None
            },
            /* Issue #127 — behind every older field for the same reason. */
            utc_offset: if u.ratio(1, 2).unwrap_or(false) {
                *u.choose(&[
                    Some(0),
                    Some(180),
                    Some(-300),
                    Some(1440),
                    Some(i32::MIN),
                    None,
                ])
                .ok()?
            } else {
                None
            },
        },
        23 => Command::InsertTextBox {
            at: Some(pos(u)),
            width_emu: small_i64(u, 5_000_000),
            height_emu: small_i64(u, 5_000_000),
        },
        24 => Command::SetTableProperties {
            table_path: BlockPath::top(small(u, 3)),
            patch: TablePropertiesPatch {
                bidi_visual: if u.ratio(1, 2).unwrap_or(true) {
                    Some(u.ratio(1, 2).unwrap_or(false))
                } else {
                    None
                },
                ..Default::default()
            },
        },
        25 => Command::MoveImage {
            path: BlockPath::top(small(u, 3)),
            at: small(u, 40),
            offset_h_emu: emu_or_hostile(u, 2_000_000),
            offset_v_emu: emu_or_hostile(u, 2_000_000),
            story: story_chain(u),
        },
        _ => Command::ExitHeaderFooter,
    })
}

/// Issue #815 - an optional space before / after.
fn maybe_gap(u: &mut Unstructured) -> Option<f32> {
    u.ratio(2, 3)
        .unwrap_or(false)
        .then(|| unsigned_points_or_hostile(u, 80))
}

/// Issue #998 - the place of a page setup command, or none: the sections the
/// live selection touches.
fn maybe_pos(u: &mut Unstructured) -> Option<LogicalPos> {
    u.ratio(1, 2).unwrap_or(false).then(|| pos(u))
}

/// Issues #460 / #705 / #729 - the section's text columns: equal ones or a
/// width list, `count` and the length of the list around Word's 45 a
/// quarter of the time, every measure at the 22 in bound's edges now and
/// then; and, one draw in five, the section's direction.
fn gen_columns_command(u: &mut Unstructured) -> Command {
    if u.ratio(1, 4).unwrap_or(false) {
        return gen_page_decor_command(u);
    }
    let at = maybe_pos(u);
    if u.ratio(1, 5).unwrap_or(false) {
        return Command::SetSectionDirection {
            at,
            direction: if u.ratio(1, 2).unwrap_or(false) {
                Direction::Rtl
            } else {
                Direction::Ltr
            },
        };
    }
    let past_the_limit = u.ratio(1, 4).unwrap_or(false);
    let count = if past_the_limit {
        [0, 44, 45, 46, u8::MAX][small(u, 4) as usize]
    } else {
        small(u, 3) as u8 + 1
    };
    let listed = match u.ratio(1, 2) {
        Ok(true) if past_the_limit => 44 + small(u, 2),
        Ok(true) => small(u, 4),
        _ => 0,
    };
    Command::SetColumns {
        at,
        count,
        gutter_pt: unsigned_points_or_hostile(u, 40),
        cols: (0..listed)
            .map(|_| BridgeColumn {
                width_pt: unsigned_points_or_hostile(u, 300),
                space_pt: unsigned_points_or_hostile(u, 40),
            })
            .collect(),
        separator: u.arbitrary().unwrap_or(None),
    }
}

/// Issue #865 - page borders and line numbers: any sides, pages and restart,
/// the widths, counts and distances around Word's limits.
fn gen_page_decor_command(u: &mut Unstructured) -> Command {
    let count = |u: &mut Unstructured, edges: [u32; 5]| {
        u.ratio(2, 3)
            .unwrap_or(false)
            .then(|| u.choose(&edges).copied().unwrap_or(1))
    };
    match small(u, 3) {
        0 => {
            let line = border_stroke(u);
            Command::SetPageBorders {
                at: maybe_pos(u),
                borders: PageBordersPatch {
                    sides: u.arbitrary().unwrap_or_default(),
                    style: line.as_ref().map(|s| s.style),
                    size_eighth_pt: line.map(|s| s.size_eighth_pt),
                    color: u.arbitrary().unwrap_or_default(),
                    shadow: None,
                },
                pages: u.arbitrary().unwrap_or_default(),
            }
        }
        1 => Command::SetLineNumbering {
            at: maybe_pos(u),
            numbering: u.ratio(3, 4).unwrap_or(true).then(|| LineNumberingPatch {
                restart: u.arbitrary().unwrap_or_default(),
                count_by: count(u, [0, 1, 5, 100, 101]),
                start_at: count(u, [0, 1, 7, 32_767, 32_768]),
                distance_pt: u
                    .ratio(1, 2)
                    .unwrap_or(false)
                    .then(|| unsigned_points_or_hostile(u, 40)),
            }),
        },
        2 => Command::SuppressLineNumbers {
            range: Some(range(u)),
            suppress: u.arbitrary().unwrap_or(true),
        },
        _ => Command::SetDropCap {
            at: Some(pos(u)),
            drop_cap: BridgeDropCap {
                kind: u.arbitrary().unwrap_or_default(),
                lines: u.choose(&[0, 1, 3, 10, 11]).copied().unwrap_or(3),
                distance_pt: unsigned_points_or_hostile(u, 40),
                font_family: u
                    .ratio(1, 4)
                    .unwrap_or(false)
                    .then(|| "Liberation Serif".to_owned()),
            },
            /* The event log's: any size a stored row could hold. */
            measured: u.arbitrary().unwrap_or_default(),
        },
    }
}

/// Issue #503 - the page / paragraph point commands the curated arms above
/// do not reach: `SetPageMargins`, `SetTabStops` and `ModifyStyle`'s
/// paragraph patch, each with Word's 22 in bound's edges (and absurd
/// finite values) a quarter of the time per field, so the command path's
/// `OutOfRange` refusals and the section-aware text-area check are
/// exercised, and every accepted value is held to the model invariant.
/// Residue: `SetCellBorders` / `SetParagraphBorders` with stroke widths at
/// Word's 2..=96 edges, and tab-stop lists around Word's 64.
/// Issue #874: `SetPageSetup`, any of its parts together.
fn gen_measure_command(u: &mut Unstructured) -> Option<Command> {
    let some = |u: &mut Unstructured| u.ratio(1, 2).unwrap_or(false);
    Some(match small(u, 7) {
        7 => Command::SetParagraphProperties {
            range: u.ratio(3, 4).unwrap_or(true).then(|| range(u)),
            patch: paragraph_patch(u),
        },
        4 => Command::SetParagraphSpacing {
            range: Some(range(u)),
            before_pt: maybe_gap(u),
            after_pt: maybe_gap(u),
        },
        2 => Command::SetCellBorders {
            table_path: BlockPath::top(small(u, 3)),
            row: small(u, 2),
            col: small(u, 2),
            borders: hostile_borders(u),
        },
        3 => Command::SetParagraphBorders {
            range: Some(range(u)),
            borders: hostile_borders(u),
            edges: some(u).then(|| u.arbitrary().unwrap_or_default()),
        },
        5 => Command::SetPageSetup {
            at: maybe_pos(u),
            apply_to: u.arbitrary().unwrap_or_default(),
            paper: some(u).then(|| PaperSize {
                width_pt: unsigned_points_or_hostile(u, 900),
                height_pt: unsigned_points_or_hostile(u, 900),
            }),
            orientation: some(u)
                .then(|| PageOrientation::arbitrary(u).ok())
                .flatten(),
            direction: some(u).then(|| Direction::arbitrary(u).ok()).flatten(),
            margins: some(u).then(|| {
                let mut side = || some(u).then(|| unsigned_points_or_hostile(u, 120));
                BridgePageMargins {
                    top_pt: side(),
                    right_pt: side(),
                    bottom_pt: side(),
                    left_pt: side(),
                }
            }),
            mirror_margins: some(u).then(|| some(u)),
            vertical_alignment: some(u).then(|| u.arbitrary().unwrap_or_default()),
        },
        0 => Command::SetPageMargins {
            at: maybe_pos(u),
            top_pt: unsigned_points_or_hostile(u, 120),
            right_pt: unsigned_points_or_hostile(u, 120),
            bottom_pt: unsigned_points_or_hostile(u, 120),
            left_pt: unsigned_points_or_hostile(u, 120),
        },
        1 => {
            let kinds = [
                BridgeTabKind::Left,
                BridgeTabKind::Center,
                BridgeTabKind::Right,
                BridgeTabKind::Decimal,
                BridgeTabKind::Clear,
                BridgeTabKind::Bar,
            ];
            /* A quarter of the time a list around Word's 64-stop limit. */
            let n = if u.ratio(1, 4).unwrap_or(false) {
                60 + small(u, 9) as usize
            } else {
                small(u, 3) as usize + 1
            };
            let mut stops = Vec::with_capacity(n);
            for _ in 0..n {
                stops.push(BridgeTabStop {
                    position_pt: points_or_hostile(u, 400),
                    kind: *u.choose(&kinds).ok()?,
                    leader: None,
                });
            }
            Command::SetTabStops {
                range: Some(range(u)),
                stops,
            }
        }
        _ => {
            let indent_start_pt = some(u).then(|| points_or_hostile(u, 200));
            let indent_end_pt = some(u).then(|| points_or_hostile(u, 200));
            let first_line_pt = some(u).then(|| points_or_hostile(u, 200));
            let line_spacing_multiplier = some(u).then(|| multiplier_or_hostile(u));
            let (space_before_pt, space_after_pt) = (maybe_gap(u), maybe_gap(u));
            let effects = some(u).then(|| bridge::TextEffectsPatch {
                hidden: some(u).then(|| some(u)),
                spacing_pt: some(u).then(|| points_or_hostile(u, 20)),
                scale_pct: some(u).then(|| points_or_hostile(u, 600)),
                position_pt: some(u).then(|| points_or_hostile(u, 20)),
                kerning_from_pt: some(u).then(|| points_or_hostile(u, 40)),
                ..u.arbitrary().unwrap_or_default()
            });
            Command::ModifyStyle {
                style_id: "Normal".to_string(),
                properties: BridgeStyleProperties {
                    para_props: Some(BridgeParaPropertiesPatch {
                        indent_start_pt,
                        indent_end_pt,
                        first_line_pt,
                        line_spacing_multiplier,
                        space_before_pt,
                        space_after_pt,
                        ..Default::default()
                    }),
                    run_props: Some(bridge::BridgeSpanStylePatch {
                        effects,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            }
        }
    })
}

/// Issue #1214 - what the Paragraph dialog sends: any switches, the measures
/// at their bounds and past them, and settings given back to the style.
fn paragraph_patch(u: &mut Unstructured) -> bridge::ParagraphPropertiesPatch {
    let some = |u: &mut Unstructured| u.ratio(1, 2).unwrap_or(false);
    let mut patch: bridge::ParagraphPropertiesPatch = u.arbitrary().unwrap_or_default();
    patch.from_style.truncate(16);
    let set = &mut patch.set;
    set.outline_level = some(u).then(|| small(u, 10) as u8);
    for indent in [
        &mut set.start_pt,
        &mut set.end_pt,
        &mut set.left_pt,
        &mut set.right_pt,
        &mut set.first_line_pt,
    ] {
        *indent = some(u).then(|| points_or_hostile(u, 200));
    }
    (set.before_pt, set.after_pt) = (maybe_gap(u), maybe_gap(u));
    set.line = some(u).then(|| match small(u, 2) {
        0 => bridge::LineDistance::Multiple {
            lines: multiplier_or_hostile(u),
        },
        1 => bridge::LineDistance::AtLeast {
            pt: unsigned_points_or_hostile(u, 60),
        },
        _ => bridge::LineDistance::Exactly {
            pt: unsigned_points_or_hostile(u, 60),
        },
    });
    patch
}

fn cell_margins(u: &mut Unstructured) -> bridge::CellMarginSides {
    let some = |u: &mut Unstructured| u.ratio(1, 2).unwrap_or(false);
    bridge::CellMarginSides {
        top: some(u).then(|| unsigned_points_or_hostile(u, 40)),
        start: some(u).then(|| unsigned_points_or_hostile(u, 40)),
        bottom: None,
        end: some(u).then(|| unsigned_points_or_hostile(u, 400)),
    }
}

/// Issue #864 - the table tools (style and options, sizes, distribute,
/// AutoFit, sort) over small, usually existing grids: built-in, undefined
/// and no styles, measures at Word's bounds and past them, journalled
/// `measured` lists of the wrong length and with hostile entries.
fn gen_table_command(u: &mut Unstructured) -> Option<Command> {
    use bridge::{
        Alignment, CellFill, CellMarginsPatch, CellVerticalAlignment, ParagraphSortKey,
        TableAlignment, TableAutoFit, TableAxis, TableCellsPatch, TableColumnsPatch, TableLine,
        TableRowHeight, TableRowsPatch, TableSortKey, TableSortKind, TableStyleOptions, TableWidth,
    };
    let table_path = BlockPath::top(small(u, 3));
    let (from, to) = (small(u, 4), small(u, 4));
    let some = |u: &mut Unstructured| u.ratio(1, 2).unwrap_or(false);
    let measured = |u: &mut Unstructured| -> Vec<i32> {
        let n = if some(u) { 0 } else { small(u, 5) };
        (0..n)
            .map(|_| {
                *u.choose(&[0, 1, 400, 2_406, 31_680, -5, i32::MAX, i32::MIN])
                    .unwrap_or(&0)
            })
            .collect()
    };
    let width = |u: &mut Unstructured| match small(u, 2) {
        0 => TableWidth::Auto,
        1 => TableWidth::Points {
            points: unsigned_points_or_hostile(u, 500),
        },
        _ => TableWidth::Percent {
            percent: unsigned_points_or_hostile(u, 100),
        },
    };
    Some(match small(u, 16) {
        10 => Command::GetTableFrames { page: small(u, 3) },
        12 => Command::SelectTableLines {
            table_path,
            axis: *u.choose(&[TableAxis::Rows, TableAxis::Columns]).ok()?,
            from,
            to: if some(u) { to } else { u32::MAX },
        },
        11 => Command::MoveTableLine {
            table_path,
            line: match some(u) {
                true => TableLine::BehindColumn { col: from },
                false => TableLine::UnderRow { row: from },
            },
            by: *u
                .choose(&[0, 40, -40, 2_000, -2_000, i32::MAX, i32::MIN])
                .ok()?,
            measured: measured(u),
        },
        15 => Command::SplitCells {
            table_path,
            from_row: from,
            from_col: small(u, 4),
            to_row: to,
            to_col: small(u, 4),
            columns: *u.choose(&[2, 1, 3, 0, 62, u32::MAX]).ok()?,
            rows: *u.choose(&[1, 2, 3, 0, 40_000, u32::MAX]).ok()?,
            merge_first: some(u),
        },
        6 => Command::DeleteTableSelection {
            axis: *u.choose(&[TableAxis::Rows, TableAxis::Columns]).ok()?,
        },
        0 => Command::ApplyTableStyle {
            table_path,
            style_id: some(u).then(|| {
                let ids = [
                    "TableGrid",
                    "GridTable4-Accent1",
                    "ListTable7Colorful",
                    "PlainTable3",
                    "TableNormal",
                    "NoSuchStyle",
                ];
                (*u.choose(&ids).unwrap_or(&"TableGrid")).to_string()
            }),
        },
        1 => Command::GetTableStyleGallery {
            accent: some(u).then(|| small(u, 9) as u8),
        },
        2 => Command::DistributeTable {
            table_path,
            axis: *u.choose(&[TableAxis::Rows, TableAxis::Columns]).ok()?,
            from,
            to,
            measured: measured(u),
        },
        3 => Command::AutoFitTable {
            table_path,
            mode: *u
                .choose(&[
                    TableAutoFit::Contents,
                    TableAutoFit::Window,
                    TableAutoFit::Fixed,
                ])
                .ok()?,
            measured: measured(u),
        },
        4 => {
            let mut keys = Vec::new();
            for _ in 0..small(u, 4) {
                keys.push(TableSortKey {
                    column: small(u, 4),
                    kind: *u
                        .choose(&[
                            TableSortKind::Text,
                            TableSortKind::Number,
                            TableSortKind::Date,
                        ])
                        .ok()?,
                    descending: some(u),
                });
            }
            Command::SortTable {
                table_path,
                from,
                to,
                keys,
                header: some(u),
            }
        }
        5 => Command::GetTableProperties,
        7 => Command::SortParagraphs {
            keys: (0..u.int_in_range(0..=4).unwrap_or(1))
                .map(|_| ParagraphSortKey {
                    field: some(u).then(|| small(u, 3)),
                    kind: u.arbitrary().unwrap_or_default(),
                    descending: some(u),
                })
                .collect(),
            separator: u.arbitrary().unwrap_or_default(),
            header: some(u),
        },
        8 => Command::ConvertTextToTable {
            separator: u.arbitrary().unwrap_or_default(),
            columns: small(u, 65),
        },
        9 => Command::ConvertTableToText {
            separator: u.arbitrary().unwrap_or_default(),
        },
        13 => Command::MoveParagraphs { up: some(u) },
        14 => Command::SplitTable,
        _ => Command::SetTableProperties {
            table_path,
            patch: TablePropertiesPatch {
                bidi_visual: None,
                alignment: some(u).then_some(TableAlignment::Center),
                style_options: some(u).then(|| TableStyleOptions {
                    header_row: some(u),
                    total_row: some(u),
                    ..Default::default()
                }),
                indent_pt: some(u).then(|| points_or_hostile(u, 200)),
                width: some(u).then(|| width(u)),
                rows: some(u).then(|| TableRowsPatch {
                    from,
                    to,
                    header: some(u).then(|| some(u)),
                    allow_break: some(u).then(|| some(u)),
                    height: some(u).then(|| {
                        let points = unsigned_points_or_hostile(u, 200);
                        match small(u, 2) {
                            0 => TableRowHeight::Auto,
                            1 => TableRowHeight::AtLeast { points },
                            _ => TableRowHeight::Exactly { points },
                        }
                    }),
                }),
                columns: some(u).then(|| TableColumnsPatch {
                    from,
                    to,
                    width: Some(width(u)),
                }),
                cells: some(u).then(|| TableCellsPatch {
                    from_row: from,
                    from_col: to,
                    to_row: small(u, 4),
                    to_col: small(u, 4),
                    vertical: some(u).then_some(CellVerticalAlignment::Bottom),
                    horizontal: some(u).then_some(Alignment::Center),
                    fill: some(u).then(|| match some(u) {
                        true => u.arbitrary().unwrap_or_default(),
                        false => CellFill::None,
                    }),
                    borders: some(u).then(|| hostile_borders(u)),
                    margins: some(u).then(|| match some(u) {
                        true => CellMarginsPatch::Own {
                            margins: cell_margins(u),
                        },
                        false => CellMarginsPatch::Table,
                    }),
                    text_direction: some(u).then(|| u.arbitrary().unwrap_or_default()),
                }),
                cell_margins: some(u).then(|| cell_margins(u)),
            },
        },
    })
}

/// Selection / undo / caret motions — thrown into the mix unweighted
/// against the category list above since they interact with every
/// category (undo after a table edit, caret motion through a story, …).
fn gen_selection_command(u: &mut Unstructured) -> Option<Command> {
    Some(match small(u, 6) {
        0 => Command::SetSelection {
            range: range(u),
            caret: pos(u),
        },
        1 => Command::ExtendSelection {
            to: pos(u),
            modifier: *u
                .choose(&[
                    SelectionModifier::None,
                    SelectionModifier::Shift,
                    SelectionModifier::Alt,
                    SelectionModifier::ShiftAlt,
                ])
                .ok()?,
        },
        2 => Command::SelectAll,
        3 => Command::MoveCaret {
            direction: *u
                .choose(&[
                    MoveDirection::Left,
                    MoveDirection::Right,
                    MoveDirection::Up,
                    MoveDirection::Down,
                    MoveDirection::WordLeft,
                    MoveDirection::WordRight,
                    MoveDirection::LineHome,
                    MoveDirection::LineEnd,
                    MoveDirection::DocHome,
                    MoveDirection::DocEnd,
                    MoveDirection::PageDown,
                    MoveDirection::PageUp,
                    MoveDirection::ParagraphUp,
                    MoveDirection::ParagraphDown,
                ])
                .ok()?,
            extend: u.ratio(1, 2).unwrap_or(false),
        },
        4 => Command::Undo,
        // Issue #850 — a page the short fuzz documents may really have (0
        // and the first pages past the end included).
        5 => Command::GoToPage { page: small(u, 6) },
        _ => Command::Redo,
    })
}

/// Issues #1298 / #1299 / #1300 - styles of the user's own: names that are fine,
/// that are taken (by the command before, or by Word) and that nothing can have,
/// over parents that are there, latent or unknown; a style that goes again.
fn gen_style_command(u: &mut Unstructured) -> Option<Command> {
    const NAMES: [&str; 9] = [
        "Own",
        "own ",
        "Own 2",
        "\u{646}\u{645}\u{637}",
        "Own Char",
        "Heading 1",
        "a,b",
        "",
        "Normal",
    ];
    const IDS: [&str; 9] = [
        "Normal", "Own", "Own2", "Style1", "OwnChar", "Heading1", "Emphasis", "Nowhere", "",
    ];
    fn id(u: &mut Unstructured) -> Option<String> {
        u.choose(&IDS).ok().map(|id| (*id).to_owned())
    }
    fn maybe_id(u: &mut Unstructured) -> Option<String> {
        u.ratio(1, 2).unwrap_or(false).then(|| id(u)).flatten()
    }
    Some(match small(u, 5) {
        0 => Command::UpdateStyle { style_id: id(u)? },
        1 => Command::DeleteStyle { style_id: id(u)? },
        /* Issue #1300 - circles, names that are taken, parents that go. */
        2 => Command::ModifyStyle {
            style_id: id(u)?,
            properties: BridgeStyleProperties {
                based_on: maybe_id(u),
                clear_based_on: u.ratio(1, 5).ok(),
                next: maybe_id(u),
                display_name: u.ratio(1, 3).ok()?.then(|| NAMES[2].to_owned()),
                ..Default::default()
            },
        },
        _ => Command::NewStyle {
            name: (*u.choose(&NAMES).ok()?).to_owned(),
            kind: match u.ratio(1, 3).unwrap_or(false) {
                true => bridge::StyleKind::Character,
                false => bridge::StyleKind::Paragraph,
            },
            based_on: maybe_id(u),
            next: maybe_id(u),
        },
    })
}

/// Field authoring — small, separate category (not "format" or "table")
/// that still exercises real document mutation + layout re-resolution.
fn gen_field_command(u: &mut Unstructured) -> Option<Command> {
    Some(match u.int_in_range(0..=5u8).ok()? {
        /* Issue #81 — TOC insertion + F9 regeneration (the page-number
        post-pass runs a bounded fixed point over full paginations). */
        0 => Command::InsertToc {
            at: Some(pos(u)),
            switches: bridge::TocSwitches {
                outline_min: u.int_in_range(0..=9).ok()?,
                outline_max: u.int_in_range(0..=9).ok()?,
                hyperlinks: u.ratio(1, 2).unwrap_or(true),
                hide_in_web: true,
                use_outline_levels: u.ratio(1, 2).unwrap_or(true),
                page_numbers: u.ratio(3, 4).unwrap_or(true),
            },
        },
        1 => Command::UpdateFields,
        _ => Command::InsertField {
            at: Some(pos(u)),
            kind: *u
                .choose(&[
                    FieldKind::Page,
                    FieldKind::NumPages,
                    FieldKind::Date,
                    FieldKind::LongDate,
                    FieldKind::HijriDate,
                    FieldKind::ChapterTitle,
                ])
                .ok()?,
        },
    })
}

/// Issue #866 — bookmarks (a few names, so adding, going to and deleting
/// meet the same one; some are refused) and captions. Issue #1050 — page
/// numbers.
fn gen_reference_command(u: &mut Unstructured) -> Option<Command> {
    let name = |u: &mut Unstructured| {
        let names = [
            "One",
            "one",
            "Zwei_2",
            "\u{641}\u{635}\u{644}",
            "two words",
            "_Ref7",
            "",
        ];
        Some((*u.choose(&names).ok()?).to_string())
    };
    Some(match small(u, 12) {
        10 => Command::InsertPageNumbers {
            area: *u
                .choose(&[HeaderFooterArea::Header, HeaderFooterArea::Footer])
                .ok()?,
            place: u.arbitrary().ok()?,
            with_count: u.arbitrary().ok()?,
            role: u.arbitrary().ok()?,
        },
        11 => Command::RemovePageNumbers,
        12 => Command::SetPageNumbering {
            format: (*u
                .choose(&[
                    "decimal",
                    "lowerRoman",
                    "numberInDash",
                    "arabicAbjad",
                    "none",
                ])
                .ok()?)
            .to_string(),
            start_at: u.arbitrary().ok()?,
            chapter: u.arbitrary().ok()?,
        },
        8 => Command::InsertReference {
            bookmark: Some(name(u)?),
            at: None,
            content: u.arbitrary().ok()?,
            link: u.arbitrary().ok()?,
        },
        9 => Command::InsertReference {
            bookmark: None,
            at: Some(pos(u)),
            content: u.arbitrary().ok()?,
            link: u.arbitrary().ok()?,
        },
        4 => Command::GetCaptionContext {
            picture: None,
            chapter: u.arbitrary().ok()?,
        },
        7 => Command::InsertTableOfFigures {
            label: (*u
                .choose(&["Figure", "\u{634}\u{643}\u{644}", "a \"b\\ c", ""])
                .ok()?)
            .to_string(),
            with_number: u.arbitrary().ok()?,
        },
        5 | 6 => Command::InsertCaption {
            label: (*u
                .choose(&["Figure", "Table", "\u{634}\u{643}\u{644}", "a \"b\\ c", ""])
                .ok()?)
            .to_string(),
            text: (*u.choose(&["", ": text", "text"]).ok()?).to_string(),
            number: u.arbitrary().ok()?,
            above: u.arbitrary().ok()?,
            without_label: u.arbitrary().ok()?,
            picture: None,
            chapter: u.arbitrary().ok()?,
        },
        0 | 1 => Command::AddBookmark { name: name(u)? },
        2 => Command::GoToPlace {
            place: DocumentPlace::Bookmark { name: name(u)? },
            select: u.arbitrary().ok()?,
        },
        _ => Command::DeleteBookmark { name: name(u)? },
    })
}

/// Issue #80 notes — insert a footnote / endnote at a curated position
/// (which ENTERS the new note story), or leave the story again. Paired so
/// the story-aware selection / edit paths see real note stories, not just
/// the blind half's rarely-well-formed positions.
fn gen_note_command(u: &mut Unstructured) -> Option<Command> {
    use bridge::{LineNumberRestart, NoteNumbering, NotesToConvert};
    Some(match small(u, 5) {
        0 => Command::InsertFootnote { at: Some(pos(u)) },
        1 => Command::InsertEndnote { at: Some(pos(u)) },
        2 => Command::GoToNote,
        /* Issue #1340 */
        4 => Command::ConvertNotes {
            notes: *u
                .choose(&[
                    NotesToConvert::This,
                    NotesToConvert::Footnotes,
                    NotesToConvert::Endnotes,
                    NotesToConvert::All,
                ])
                .ok()?,
        },
        /* Issue #1339 */
        3 => {
            let format = u.choose(&["decimal", "upperRoman", "custom", "none"]);
            let format = (*format.ok()?).to_owned();
            let pattern = *u
                .choose(&["١, ٢, ٣, ...", "001, 002, ...", "", "ç, a"])
                .ok()?;
            Command::SetNoteNumbering {
                endnotes: u.ratio(1, 2).unwrap_or(false),
                numbering: NoteNumbering {
                    pattern: (format == "custom").then(|| pattern.to_owned()),
                    format,
                    start_at: *u.choose(&[1, 5, 16_383, 0, u32::MAX]).ok()?,
                    restart: *u
                        .choose(&[
                            LineNumberRestart::Continuous,
                            LineNumberRestart::EachSection,
                            LineNumberRestart::EachPage,
                        ])
                        .ok()?,
                },
                whole_document: u.ratio(1, 2).unwrap_or(false),
            }
        }
        _ => Command::ExitHeaderFooter,
    })
}

/// Issues #1221 / #1223 — the format of a list over the live selection or a
/// curated range: what the menus offer, and what the command refuses.
fn gen_list_command(u: &mut Unstructured) -> Option<Command> {
    use bridge::{HeadingNumbers, ListFormat, ListNumbering, ListScheme};
    let place = |u: &mut Unstructured| u.ratio(1, 2).unwrap_or(false).then(|| range(u));
    let word = |u: &mut Unstructured, of: &[&str]| -> Option<String> {
        Some((*u.choose(of).ok()?).to_owned())
    };
    Some(match small(u, 11) {
        0 => Command::GetNumbering,
        1 => Command::SetListNumbering {
            at: None,
            mode: *u
                .choose(&[
                    ListNumbering::Restart,
                    ListNumbering::Continue,
                    ListNumbering::StartAt { value: 0 },
                    ListNumbering::StartAt { value: 32_767 },
                    ListNumbering::StartAt { value: u32::MAX },
                ])
                .ok()?,
        },
        10 => Command::SetHeadingNumbers { numbers: None },
        11 => Command::SetHeadingNumbers {
            numbers: Some(HeadingNumbers {
                word: word(
                    u,
                    &[
                        "",
                        "Chapter",
                        "\u{627}\u{644}\u{641}\u{635}\u{644}",
                        " ",
                        "%2",
                        "%",
                    ],
                )?,
                arabic_digits: bool::arbitrary(u).ok()?,
            }),
        },
        2 => Command::ChangeListLevel {
            range: place(u),
            delta: *u.choose(&[1, -1, i8::MAX, i8::MIN]).ok()?,
        },
        3 | 4 => Command::SetListFormat {
            range: place(u),
            format: ListFormat::Levels {
                scheme: ListScheme::arbitrary(u).ok()?,
            },
        },
        5 => Command::SetListFormat {
            range: place(u),
            format: ListFormat::Bullet {
                text: word(u, &["•", "–", "✓", "%1", "", "\u{F0B7}"])?,
            },
        },
        _ => Command::SetListFormat {
            range: place(u),
            format: ListFormat::Number {
                format: word(
                    u,
                    &[
                        "decimal",
                        "lowerRoman",
                        "arabicAlpha",
                        "custom",
                        "bullet",
                        "?",
                    ],
                )?,
                pattern: match small(u, 2) {
                    0 => Some("\u{661}, \u{662}, \u{663}, ...".to_owned()),
                    1 => Some("001, 002, ...".to_owned()),
                    _ => None,
                },
                before: word(u, &["", "(", "%1", "%", "Chapter "])?,
                after: word(u, &["", ".", ")", " -", "%2"])?,
            },
        },
    })
}

/// What a chart is to say, one in a while no chart at all.
fn chart_data(u: &mut Unstructured) -> Option<ChartData> {
    let rows = small(u, 6) as usize;
    let series = (0..small(u, 4))
        .map(|i| {
            let values = (0..rows).map(|_| u.arbitrary().unwrap_or(None)).collect();
            ChartSeriesData {
                name: text(u),
                values,
                source: u.ratio(3, 4).unwrap_or(true).then_some(i),
            }
        })
        .collect();
    Some(ChartData {
        kind: u.arbitrary().ok()?,
        title: u.ratio(1, 2).unwrap_or(false).then(|| text(u)),
        legend: u.arbitrary().ok()?,
        labels: u.arbitrary().ok()?,
        categories: (0..rows).map(|_| text(u)).collect(),
        series,
    })
}

/// Inline images + issue #82 text wrap. `InsertImage` lands a real
/// image (tiny placeholder bytes — the native harness never decodes
/// them; dimensions from tiny to `u32`-scale to stress the EMU math and
/// the wrap geometry), then `SetImageWrap` addresses it by paragraph
/// path + byte offset — curated so it actually hits an image often,
/// with every wrap mode, instead of only the blind half's reject path.
fn gen_image_command(u: &mut Unstructured) -> Option<Command> {
    Some(match small(u, 11) {
        0 => Command::InsertImage {
            at: Some(pos(u)),
            image: ImageBlob {
                bytes: vec![0x89, b'P', b'N', b'G'],
                mime: "image/png".to_string(),
                width: if u.ratio(1, 8).unwrap_or(false) {
                    u32::arbitrary(u).ok()?
                } else {
                    small(u, 2000)
                },
                height: if u.ratio(1, 8).unwrap_or(false) {
                    u32::arbitrary(u).ok()?
                } else {
                    small(u, 2000)
                },
            },
            fit: *u
                .choose(&[ImageFit::Original, ImageFit::FitWidth, ImageFit::FitPage])
                .ok()?,
            more: Vec::new(),
            pasted: false,
        },
        /* Issue #459 - `ResizeImage` with hostile integer extents: the
        `i64` extremes, zero, and the 22 in bound +-1 (the guard refuses the
        out-of-range ones; an in-range one must keep every picture inside
        the bound). `at` is often 0 so a resize lands on a freshly inserted
        picture. */
        1 => Command::ResizeImage {
            path: BlockPath::top(small(u, 3)),
            at: if u.ratio(1, 2).unwrap_or(true) {
                0
            } else {
                small(u, 40)
            },
            width_emu: emu_or_hostile(u, 5_000_000),
            height_emu: emu_or_hostile(u, 5_000_000),
            story: story_chain(u),
        },
        /* Issue #853 - crops from none to beyond the whole picture (and as
        far outwards), any angle, a size and a place that may be hostile. */
        3 => Command::SetImageFraming {
            path: BlockPath::top(small(u, 3)),
            at: if u.ratio(1, 2).unwrap_or(true) {
                0
            } else {
                small(u, 40)
            },
            framing: PictureFraming {
                crop_left: small_i64(u, 60_000) as i32,
                crop_top: small_i64(u, 60_000) as i32,
                crop_right: small_i64(u, 60_000) as i32,
                crop_bottom: if u.ratio(1, 8).unwrap_or(false) {
                    i32::arbitrary(u).ok()?
                } else {
                    small_i64(u, 60_000) as i32
                },
                rotation: i32::arbitrary(u).ok()?,
                flip_h: u.ratio(1, 2).unwrap_or(false),
                flip_v: u.ratio(1, 2).unwrap_or(false),
            },
            size: u.ratio(1, 2).unwrap_or(false).then(|| PictureSize {
                width_emu: emu_or_hostile(u, 5_000_000),
                height_emu: emu_or_hostile(u, 5_000_000),
            }),
            offset: u.ratio(1, 3).unwrap_or(false).then(|| PictureOffset {
                h_emu: Some(emu_or_hostile(u, 2_000_000)),
                v_emu: u
                    .ratio(1, 2)
                    .unwrap_or(false)
                    .then(|| emu_or_hostile(u, 2_000_000)),
            }),
            story: story_chain(u),
        },
        /* Issue #896 - described, undescribed and marked again and again:
        the same markup is rewritten each time. */
        5 => Command::SetImageAltText {
            path: BlockPath::top(small(u, 3)),
            at: if u.ratio(1, 2).unwrap_or(true) {
                0
            } else {
                small(u, 40)
            },
            text: text(u),
            decorative: u.ratio(1, 2).unwrap_or(false),
            story: story_chain(u),
        },
        /* Issue #1237 - another file in the place of a picture, of a size
        that may be hostile. */
        11 => Command::ReplacePicture {
            path: BlockPath::top(small(u, 3)),
            at: if u.ratio(1, 2).unwrap_or(true) {
                0
            } else {
                small(u, 40)
            },
            image: ImageBlob {
                bytes: vec![0x89, b'P', b'N', b'G'],
                mime: "image/png".to_string(),
                width: small(u, 2000),
                height: u32::arbitrary(u).ok()?,
            },
            story: story_chain(u),
        },
        /* Issue #1304 - a shape made here or read from a file, painted again
        and again: its markup is written anew each time. */
        7 => Command::SetShapeLook {
            path: BlockPath::top(small(u, 3)),
            at: if u.ratio(1, 2).unwrap_or(true) {
                0
            } else {
                small(u, 40)
            },
            look: ShapeLookPatch {
                outline_width_emu: u
                    .ratio(1, 2)
                    .unwrap_or(false)
                    .then(|| emu_or_hostile(u, 100_000)),
                insets: u.ratio(1, 2).unwrap_or(false).then(|| ShapeInsets {
                    left_emu: emu_or_hostile(u, 200_000),
                    top_emu: small_i64(u, 200_000).abs(),
                    right_emu: small_i64(u, 200_000).abs(),
                    bottom_emu: small_i64(u, 200_000).abs(),
                }),
                ..ShapeLookPatch::arbitrary(u).ok()?
            },
            story: story_chain(u),
        },
        /* Issue #1305 - at the caret as often as at a place of its own. */
        8 => Command::InsertShape {
            at: u.ratio(1, 2).unwrap_or(false).then(|| pos(u)),
            shape: ShapePreset::arbitrary(u).ok()?,
            width_emu: emu_or_hostile(u, 1_800_000),
            height_emu: small_i64(u, 900_000).abs().max(1),
        },
        /* Issue #934 - in every header, often in place of the last one. */
        6 => Command::SetPictureWatermark {
            /* Issue #1347 - without one, the picture that is there. */
            image: u.ratio(3, 4).unwrap_or(true).then(|| ImageBlob {
                bytes: vec![0x89, b'P', b'N', b'G'],
                mime: "image/png".to_string(),
                width: small(u, 2000),
                height: u32::arbitrary(u).unwrap_or(1),
            }),
            scale: match small(u, 3) {
                0 => None,
                1 => f32::arbitrary(u).ok(),
                n => Some(n as f32 / 2.0),
            },
            washout: u.ratio(1, 2).unwrap_or(true),
        },
        /* Issue #947 - other numbers for the chart there, often of another
        size than it had. */
        9 => Command::SetChart {
            path: BlockPath::top(small(u, 3)),
            at: if u.ratio(3, 4).unwrap_or(true) {
                0
            } else {
                small(u, 40)
            },
            data: chart_data(u)?,
            story: story_chain(u),
        },
        10 => Command::InsertChart {
            data: chart_data(u)?,
        },
        _ => {
            let at = pos(u);
            Command::SetImageWrap {
                path: at.path,
                at: at.offset,
                wrap: *u
                    .choose(&[
                        ImageWrapMode::Square,
                        ImageWrapMode::Tight,
                        ImageWrapMode::Through,
                        ImageWrapMode::TopAndBottom,
                        ImageWrapMode::BehindText,
                        ImageWrapMode::InFrontOfText,
                        ImageWrapMode::Inline,
                    ])
                    .ok()?,
                story: story_chain(u),
                /* Issue #137 - measured by the engine, or as a journal says. */
                place: match u.ratio(1, 4).unwrap_or(false) {
                    true => u.arbitrary().ok(),
                    false => None,
                },
            }
        }
    })
}

/// Issue #898 - an equation is made and worked in: text that builds up, half
/// of a structure, signs in any order, and the keys inside.
fn gen_equation_command(u: &mut Unstructured) -> Option<Command> {
    let linear = |u: &mut Unstructured| {
        if u.ratio(1, 2).unwrap_or(false) {
            let signs = [
                "a",
                "x",
                "1",
                " ",
                "+",
                "-",
                ",",
                "^",
                "_",
                "/",
                "(",
                ")",
                "[",
                "|",
                "\"",
                "\\",
                "&",
                "@",
                "!",
                "\u{221A}",
                "\u{2211}",
                "\u{25A0}(",
                "\u{2588}(",
                "\u{2592}",
                "\u{2B1A}",
                "\u{2534}",
                "\u{AF}",
                "\u{302}",
                "\u{3016}",
                "\u{3017}",
                "sin ",
                "lim",
            ];
            let mut text = String::new();
            for _ in 0..=small(u, 9) {
                text.push_str(u.choose(&signs).ok()?);
            }
            return Some(text);
        }
        let texts = [
            "",
            "x^2 ",
            "a_1^b ",
            "(a+b)/c ",
            "\\sqrt(x) ",
            "\\sum_(i=1)^n ",
            "\u{25A0}(\u{2B1A}&\u{2B1A}@\u{2B1A}&\u{2B1A})",
            "\u{2B1A}/\u{2B1A}",
            "\u{2588}(a&=b@c)",
            "((((",
            "^_/",
            " ",
            "\u{2028}",
            "\u{645}\u{301}\u{1D465}",
        ];
        Some((*u.choose(&texts).ok()?).to_string())
    };
    Some(match small(u, 9) {
        0 | 1 => Command::InsertEquation {
            linear: linear(u)?,
            replace: u.ratio(1, 4).unwrap_or(false),
        },
        2..=4 => Command::InsertText {
            at: None,
            text: linear(u)?,
        },
        5 | 6 => Command::MoveCaret {
            direction: *u
                .choose(&[
                    MoveDirection::Left,
                    MoveDirection::Right,
                    MoveDirection::Up,
                    MoveDirection::Down,
                    MoveDirection::LineHome,
                    MoveDirection::LineEnd,
                    MoveDirection::NextCell,
                    MoveDirection::PrevCell,
                    MoveDirection::OutOfEquation,
                ])
                .ok()?,
            extend: u.ratio(1, 3).unwrap_or(false),
        },
        7 | 8 => Command::DeleteAtCaret {
            forward: u.ratio(1, 2).unwrap_or(false),
            by_word: u.ratio(1, 4).unwrap_or(false),
        },
        _ => Command::SetEquationLayout {
            display: u.ratio(1, 2).unwrap_or(false),
            align: u.arbitrary().ok()?,
        },
    })
}

/// Issue #206 — an image command's text-box story chain: mostly the body
/// (empty), sometimes one or two small hops (a real box at `(0, 0)` is
/// the common authored shape) and rarely a chain past the nesting cap, so
/// the story resolver's reject paths are exercised too.
fn story_chain(u: &mut Unstructured) -> Vec<TextBoxHop> {
    let n = match small(u, 8) {
        0..=4 => 0,
        5 | 6 => 1,
        7 => 2,
        _ => 3,
    };
    (0..n)
        .map(|_| TextBoxHop {
            path: BlockPath::top(small(u, 3)),
            at: small(u, 40),
        })
        .collect()
}

/// Build a sequence of up to `max_len` commands, mixing:
/// - A [`Scenario`] tag (issue #229/#261), checked FIRST every iteration —
///   `[SCENARIO_SENTINEL, index]` bypasses every percentage bucket below
///   entirely and splices in that scenario's fixed command list. See
///   `Scenario`'s doc comment for why this has to run before anything
///   else gets a chance to consume a byte.
/// - ~40% curated, small-bounded commands (`gen_targeted_command`) —
///   insert / delete / format / table / section / story, per issue #90.
/// - ~15% selection / undo / caret motion (`gen_selection_command`).
/// - ~3% field authoring (`gen_field_command`).
/// - ~4% footnotes / endnotes (`gen_note_command`, issue #80).
/// - ~5% images + wrap (`gen_image_command`, issue #82).
/// - ~5% page / paragraph point commands (`gen_measure_command`, issue
///   #503): margins, tab stops, style paragraph patches at Word's bound.
/// - ~4% bookmarks and references (`gen_reference_command`, issue #866).
/// - ~4% equations and the keys in them (`gen_equation_command`, issue #898).
/// - ~3% styles of the user's own (`gen_style_command`, issue #1298).
/// - ~21% blind `Command::arbitrary` — full wire-schema breadth, including
///   variants the curated generator never touches (`LoadDocx`, `Recover`,
///   `SaveDocument`, viewport / zoom / IME commands, …) and out-of-range
///   addresses that stress the reject paths.
///
/// Nothing is filtered or clamped on the way out (see the note above where
/// `sanitize` used to live): every generated command reaches
/// `Engine::apply_sync` exactly as the wire would deliver it.
pub fn gen_command_sequence(u: &mut Unstructured, max_len: usize) -> Vec<Command> {
    let mut out = Vec::new();
    for _ in 0..max_len {
        if u.is_empty() {
            break;
        }
        if let Some(scenario) = Scenario::peek(u) {
            // Issue #229/#261 — consume exactly the two bytes `peek`
            // looked at; `build` itself reads no further bytes, by
            // design, so no other arm's byte-consumption change (nor a
            // multi-command scenario's own length) can ever perturb this
            // again.
            let _ = u.bytes(2);
            for cmd in scenario.build() {
                record_coverage(&cmd);
                out.push(cmd);
                if out.len() >= max_len {
                    return out;
                }
            }
            if u.is_empty() {
                break;
            }
            continue;
        }
        let bucket = small(u, 99);
        let cmd = match bucket {
            0..=39 => gen_targeted_command(u),
            40..=54 => gen_selection_command(u),
            55..=57 => gen_field_command(u),
            58..=61 => gen_note_command(u),
            62..=66 => gen_image_command(u),
            67..=71 => gen_measure_command(u),
            72..=76 => gen_table_command(u),
            77..=80 => gen_reference_command(u),
            81..=84 => gen_equation_command(u),
            85..=87 => gen_list_command(u),
            88..=90 => gen_style_command(u),
            // Blind, full-schema coverage — `Arbitrary::arbitrary` only
            // consumes what it needs from `u`, so the byte stream still has
            // entropy left for further loop iterations afterward.
            _ => Command::arbitrary(u).ok(),
        };
        let Some(mut cmd) = cmd else { break };
        /* Issue #407 — any numeric field of any command, curated or blind,
        sometimes arrives NaN / ±inf (a JS `NaN` crosses the wasm boundary
        into an `f32` unchanged); the dispatcher's finite() guard must
        refuse it (`run_rpc_command` asserts the typed `InvalidArgument`). */
        if u.ratio(1, 16).unwrap_or(false) {
            cmd = poison_one_float(u, cmd);
        }
        record_coverage(&cmd);
        out.push(cmd);
        if u.is_empty() {
            break;
        }
    }
    out
}

/// Issue #407 — `cmd` with ONE of its `f32` / `f64` fields (chosen by `u`,
/// at any nesting depth, in any variant — `Option<f32>`s that are `Some`,
/// sequence elements, `Recover.log_tail` commands included) replaced by
/// `NaN`, `+inf` or `-inf`. The command round-trips through MessagePack
/// (`rmp_serde`, named fields) and [`crate::snapshot_gen::Mp`], so no
/// hand-kept list of float fields can fall behind the bridge schema.
/// A command with no float — or one that does not survive the round
/// trip — comes back unchanged.
pub fn poison_one_float(u: &mut Unstructured, cmd: Command) -> Command {
    use crate::snapshot_gen::Mp;
    /// Index paths to every float node, depth first.
    fn floats(node: &Mp, path: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        match node {
            Mp::F32(_) | Mp::F64(_) => out.push(path.clone()),
            Mp::Arr(items) => {
                for (i, item) in items.iter().enumerate() {
                    path.push(i);
                    floats(item, path, out);
                    path.pop();
                }
            }
            Mp::Map(entries) => {
                for (i, (_, value)) in entries.iter().enumerate() {
                    path.push(i);
                    floats(value, path, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    let Ok(bytes) = rmp_serde::to_vec_named(&cmd) else {
        return cmd;
    };
    let Some(mut tree) = Mp::parse(&bytes) else {
        return cmd;
    };
    let mut paths = Vec::new();
    floats(&tree, &mut Vec::new(), &mut paths);
    if paths.is_empty() {
        return cmd;
    }
    let pick = u.choose_index(paths.len()).unwrap_or(0);
    let bad = *u
        .choose(&[f64::NAN, f64::INFINITY, f64::NEG_INFINITY])
        .unwrap_or(&f64::NAN);
    let mut node = &mut tree;
    for &i in &paths[pick] {
        node = match node {
            Mp::Arr(items) => &mut items[i],
            Mp::Map(entries) => &mut entries[i].1,
            _ => unreachable!("the path was collected over containers"),
        };
    }
    *node = match node {
        Mp::F32(_) => Mp::F32(bad as f32),
        _ => Mp::F64(bad),
    };
    let mut poisoned = Vec::new();
    tree.encode(&mut poisoned);
    rmp_serde::from_slice(&poisoned).unwrap_or(cmd)
}

/* ====================================================================
Issue #177 — generator coverage audit.

`gen_command_sequence` mixes curated arms (above) with the blind
`Command::arbitrary()` half; nothing enforced that every `Command`
variant added over time got a curated arm, so a new variant could land
silently blind-only (exactly what happened to `SetTableProperties`,
`InsertTextBox` and `MoveImage` before this issue). `classify_variant`
is a **compile-time exhaustiveness check**: it matches every `Command`
variant with NO wildcard arm, so adding a bridge `Command` variant
without extending this match is a compile error in this crate — that
failure IS the audit, caught by `cargo check --manifest-path
fuzz/Cargo.toml` (this function is not `#[cfg(test)]`-gated, so a plain
`cargo check` — no `--tests` needed — already fails to build until the
new variant is classified). `command_variant_classification_is_exhaustive`
below is the executable half: it doesn't need real command instances
(match exhaustiveness is a property of the *type*, checked wherever this
function is compiled), so it exists to document the audit and to keep a
runtime-visible list of exactly which variants are curated, for the
`coverage_snapshot()` the smoke driver reports per variant.
==================================================================== */

/// One `Command` variant's issue #177 classification.
pub struct VariantInfo {
    /// The variant's identifier, e.g. `"InsertText"`.
    pub name: &'static str,
    /// Whether a curated (small-bounded) generator arm exists for this
    /// variant in `gen_targeted_command` / `gen_selection_command` /
    /// `gen_field_command` / `gen_note_command` / `gen_image_command`.
    /// `false` means the variant is reached only through the blind
    /// `Command::arbitrary()` half of `gen_command_sequence`.
    pub curated: bool,
}

/// Issue #209 — defines `classify_variant`'s match **and** [`ALL_VARIANT_NAMES`]
/// from one list, so the two can never desync. Before this macro, the match
/// below and a hand-maintained `KNOWN_VARIANT_NAMES: &[&str]` test constant
/// listed the same ~100 variant names independently; nothing enforced they
/// stayed in sync (the *match* itself is still safe on a rename — `Command::
/// $variant` is a concrete path the compiler checks — but a typo in a
/// separately hand-typed name string was not).
///
/// Each entry names a variant exactly once, as the `$variant:ident` token —
/// the same token used both in the generated `Command::$variant` match arm
/// and, via `stringify!`, as the runtime name string. There is no second,
/// independently-typed copy of the name to fall out of sync.
macro_rules! classify_variants {
    ( $( $variant:ident $( { $($field:tt)* } )? => $curated:expr ),+ $(,)? ) => {
        /// Classify every `Command` variant — issue #177. **No wildcard arm.**
        /// Ordered to match `crates/bridge/src/command.rs`'s declaration order
        /// so a side-by-side diff of the two is easy to audit.
        pub fn classify_variant(cmd: &Command) -> VariantInfo {
            match cmd {
                $(
                    Command::$variant $( { $($field)* } )? => VariantInfo {
                        name: stringify!($variant),
                        curated: $curated,
                    },
                )+
            }
        }

        /// Every name `classify_variant` can produce, generated from the
        /// exact same list that defines its match — issue #209. Used to
        /// sanity-check `coverage_snapshot`'s output (see the tests below).
        pub const ALL_VARIANT_NAMES: &[&str] = &[ $( stringify!($variant) ),+ ];
    };
}

classify_variants! {
    // ---- Phase 1 PoC ---------------------------------------------------
    Ping => false,
    LoadFont { .. } => false,
    RasterizeGlyph { .. } => false,
    ShapeAndRasterize { .. } => false,
    RenderPage { .. } => false,
    InsertText { .. } => true, // gen_targeted_command
    Undo => true,              // gen_selection_command
    Redo => true,              // gen_selection_command
    LoadDocx { .. } => false,
    SaveDocx => false,
    // ---- Phase 2 §4 ------------------------------------------------------
    Init { .. } => false,
    Recover { .. } => false,
    Snapshot { .. } => false,
    Dispose => false,
    Tick { .. } => false,
    OpenDocument { .. } => false,
    SaveDocument { .. } => false,
    ExportPdf { .. } => false,
    CloseDocument { .. } => false,
    DeleteRange { .. } => true, // gen_targeted_command
    ReplaceRange { .. } => true, // gen_targeted_command
    ApplyFormatting { .. } => true, // gen_targeted_command
    ToggleFormatting { .. } => false, // #286 — blind-only (curated arms keep their byte layout)
    SplitParagraph { .. } => true, // gen_targeted_command
    InsertImage { .. } => true, // gen_image_command
    ResizeImage { .. } => true, // gen_image_command (#459)
    MoveImage { .. } => true, // gen_targeted_command (#177)
    SetImageWrap { .. } => true, // gen_image_command
    SetSelection { .. } => true, // gen_selection_command
    ExtendSelection { .. } => true, // gen_selection_command
    SelectAll => true,        // gen_selection_command
    MoveCaret { .. } => true, // gen_selection_command
    BeginComposition { .. } => false,
    UpdateComposition { .. } => false,
    EndComposition { .. } => false,
    SetViewport { .. } => false,
    SetZoom { .. } => true, // gen_targeted_command (#177/#186)
    SetDeviceScale { .. } => true, // gen_targeted_command (#177/#186)
    SetLayoutConfig { .. } => false, // #906 — RENDER_PAGE without its page, blind-only like it
    RequestPaint { .. } => false,
    ExpandLayout { .. } => false,
    UnloadFont { .. } => false,
    RequestStats => false,
    // ---- Phase 4 §7 --------------------------------------------------------
    HitTest { .. } => false,
    HitTestInPage { .. } => false,
    PlaceCaretAtPoint { .. } => false,
    ExtendSelectionToPoint { .. } => false,
    GetImageRects => false,
    SelectWordAt { .. } => false,
    SelectParagraphAt { .. } => false,
    SelectCellAt { .. } => false,
    DeleteAtCaret { .. } => true, // gen_targeted_command
    RequestAccessibilityDelta => false,
    GetSelectionAsClipboard { .. } => false,
    PastePlain { .. } => false,
    // ---- Backlog sprint 1 --------------------------------------------------
    SetParagraphAlign { .. } => true, // gen_targeted_command
    SetParagraphDirection { .. } => true, // gen_targeted_command
    // ---- Backlog sprint 7 --------------------------------------------------
    PasteHtml { .. } => false,
    // ---- Phase 5 PR 3 — tables ----------------------------------------------
    InsertTable { .. } => true, // gen_targeted_command
    DeleteTable { .. } => false,
    InsertRow { .. } => true, // gen_targeted_command
    DeleteRow { .. } => true, // gen_targeted_command
    InsertColumn { .. } => false,
    DeleteColumn { .. } => false,
    MergeCells { .. } => true, // gen_targeted_command
    SplitCell { .. } => false,
    SetCellShading { .. } => true, // gen_targeted_command
    SetCellBorders { .. } => true, // gen_targeted_command + gen_measure_command (#503 residue)
    SetTableProperties { .. } => true, // gen_targeted_command (#177), gen_table_command
    SetColumns { .. } => true,          // gen_columns_command (#705)
    InsertPageBreak { .. } => false,
    InsertSectionBreak { .. } => true, // gen_targeted_command
    EnterHeaderFooter { .. } => true,   // gen_targeted_command
    ExitHeaderFooter => true, // gen_targeted_command fallback / gen_note_command
    SetHeaderFooterLink { .. } => false,
    SetTitlePage { .. } => false,
    SetEvenOddHeaders { .. } => false,
    InsertField { .. } => true, // gen_field_command
    InsertFootnote { .. } => true, // gen_note_command
    InsertEndnote { .. } => true, // gen_note_command
    InsertTextBox { .. } => true, // gen_targeted_command (#177)
    SetRenderDate { .. } => true, // gen_targeted_command (#177/#187)
    UpdateFields => true,          // gen_field_command
    SetFieldCodeView { .. } => false,
    SetFieldInstruction { .. } => false,
    // #862 / #1490 - the blind draw reaches it, with a place and without one
    // (the click that ends on the box the last `PlaceCaretAtPoint` hit).
    SetControlValue { .. } => false,
    InsertToc { .. } => true, // gen_field_command
    SetParagraphBorders { .. } => true, // gen_measure_command (#503 residue)
    SetPageMargins { .. } => true, // gen_measure_command (#503)
    SetPageOrientation { .. } => false,
    SetSectionDirection { .. } => true, // gen_columns_command (#705)
    SetPageBorders { .. } => true,      // gen_page_decor_command (#865)
    SetLineNumbering { .. } => true,    // gen_page_decor_command (#865)
    SuppressLineNumbers { .. } => true, // gen_page_decor_command (#865)
    SetDropCap { .. } => true,          // gen_page_decor_command (#865)
    SetPageSetup { .. } => true, // gen_measure_command (#874)
    ToggleList { .. } => true, // gen_targeted_command
    ChangeListLevel { .. } => true, // gen_list_command (#1221)
    ShiftListIndent { .. } => false,
    SetListNumbering { .. } => true, // gen_list_command (#1221)
    SetParagraphIndent { .. } => true, // gen_targeted_command
    SetLineSpacing { .. } => true,         // gen_targeted_command
    SetParagraphSpacing { .. } => true,    // gen_measure_command (#815)
    SetParagraphShading { .. } => false,
    ToggleTrackChanges { .. } => false,
    AcceptRevision { .. } => false,
    RejectRevision { .. } => false,
    AcceptAllRevisions => false,
    RejectAllRevisions => false,
    InsertComment { .. } => false,
    DeleteComment { .. } => false,
    SetTabStops { .. } => true, // gen_measure_command (#503)
    SetReviewIdentity { .. } => false,
    ApplyStyle { .. } => false,
    ResolveComment { .. } => false,
    ReplyToComment { .. } => false,
    ModifyStyle { .. } => true, // gen_measure_command (#503, paragraph patch)
    SetFontPriority { .. } => false,
    SelectUnitsInPage { .. } => false,
    // Issue #708 - the journal form of a resolved selection move; the
    // blind `Command::arbitrary()` draw reaches it (an opaque envelope,
    // almost always refused as unreadable).
    RestoreSelection { .. } => false,
    TabKey { .. } => false,
    GetStyleGallery => false,
    InsertTableAtCaret { .. } => false,
    GetTableProperties => true, // gen_table_command (#864)
    ApplyTableStyle { .. } => true, // gen_table_command (#864)
    GetTableStyleGallery { .. } => true, // gen_table_command (#864)
    DistributeTable { .. } => true, // gen_table_command (#864)
    AutoFitTable { .. } => true, // gen_table_command (#864)
    SortTable { .. } => true, // gen_table_command (#864)
    ApplyCharacterStyle { .. } => false,
    // #847 / #848 - no wire data but a unit enum: the blind draw reaches all.
    ClearFormatting { .. } => false,
    CopyFormatting => false,
    PasteFormatting => false,
    ChangeCase { .. } => false,
    FormatSelection { .. } => false,
    GetCaptionContext { .. } => true,
    InsertCaption { .. } => true,
    InsertTableOfFigures { .. } => true, // gen_reference_command (#866)
    GetReferenceTargets => false,
    InsertReference { .. } => true, // gen_reference_command (#866)
    AddBookmark { .. } => true,
    DeleteBookmark { .. } => true,
    GoToPage { .. } => true, // gen_selection_command (#850)
    GetDocumentOutline => false,
    GetFindSeed => false,
    Find { .. } => false,
    GetFindHighlights { .. } => false,
    GoToMatch { .. } => false,
    ReplaceMatch { .. } => false,
    ReplaceAllMatches { .. } => false,
    SetLink { .. } => false,
    RemoveLink => false,
    GetLinkContext => false,
    ResolveLinkAtPoint { .. } => false,
    GoToPlace { .. } => true, // gen_reference_command (#866)
    SetPageColor { .. } => false,
    SetWatermark { .. } => false,
    InsertHorizontalLine => false,
    SelectObject { .. } => false, // #1024 - the blind draw reaches it
    InsertPageNumbers { .. } => true, // gen_reference_command (#1050)
    RemovePageNumbers => true, // gen_reference_command (#1050)
    SetPageNumbering { .. } => true, // gen_reference_command (#1050)
    InsertColumnBreak => false,
    SetMarkupView { .. } => false,
    GoToChange { .. } => false,
    ResolveSelectedChanges { .. } => false,
    SetImageFraming { .. } => true, // gen_image_command (#853)
    GetPictureDetails { .. } => false,
    SetImageAltText { .. } => true, // gen_image_command (#896)
    InsertEquation { .. } => true, // gen_equation_command (#898)
    SetEquationLayout { .. } => true, // gen_equation_command (#898)
    DeleteTableSelection { .. } => true, // gen_table_command (#1064)
    SortParagraphs { .. } => true, // gen_table_command (#921)
    GetTextFields { .. } => false,
    GoToNote => true, // gen_note_command (#133)
    StepOut => false, // #167 - the blind draw reaches both
    StepIn => false,
    GetThemeColors => false,
    SetTextThemeColor { .. } => false, // #938 - the blind draw reaches it
    EditComment { .. } => false,
    GetParagraphProperties => false,
    SetParagraphProperties { .. } => true, // gen_measure_command (#1214)
    // Issue #1215 - one flag: the blind draw reaches it.
    SetAutoHyphenation { .. } => false,
    SetDocumentPassword { .. } => false,
    SetPictureWatermark { .. } => true, // gen_image_command (#934)
    SetListFormat { .. } => true, // gen_list_command (#1221)
    GetNumbering => true, // gen_list_command (#1221)
    SetHeadingNumbers { .. } => true, // gen_list_command (#1224)
    SetFormattingMarks { .. } => false, // #1261 - the blind draw reaches it
    ConvertTextToTable { .. } => true, // gen_table_command (#920)
    ConvertTableToText { .. } => true, // gen_table_command (#920)
    SetShapeLook { .. } => true, // gen_image_command (#1304)
    InsertShape { .. } => true, // gen_image_command (#1305)
    NewStyle { .. } => true, // gen_style_command (#1298)
    UpdateStyle { .. } => true, // gen_style_command (#1299)
    InsertTextWrappingBreak => false, // #1077 - the blind draw reaches it
    StopProtection { .. } => false,     // #447 - the blind draw reaches both
    ProtectDocument { .. } => false,
    GetChart { .. } => false,
    SetChart { .. } => true, // gen_image_command (#947)
    SetNoteNumbering { .. } => true, // gen_note_command (#1339)
    SetCaretReading { .. } => false, // #1322 - the blind draw reaches it
    InsertChart { .. } => true, // gen_image_command (#947)
    GetTableFrames { .. } => true, // gen_table_command (#1175)
    MoveTableLine { .. } => true, // gen_table_command (#1175)
    SelectTableLines { .. } => true, // gen_table_command (#1175)
    ApplyFormattingPatches { .. } => false, // #1345 - the blind draw reaches it
    ConvertNotes { .. } => true, // gen_note_command (#1340)
    MoveParagraphs { .. } => true, // gen_table_command (#1240)
    ReplacePicture { .. } => true, // gen_image_command (#1237)
    GetStyleProperties { .. } => false,
    DeleteStyle { .. } => true, // gen_style_command (#1300)
    SplitTable => true, // gen_table_command (#1356)
    SplitCells { .. } => true, // gen_table_command (#1355)
    DropSelection { .. } => false, // #1239 - the blind draw reaches it
}

thread_local! {
    static COVERAGE: RefCell<BTreeMap<&'static str, usize>> = const { RefCell::new(BTreeMap::new()) };
}

/// Clear the per-variant generation counters — called once before a
/// fresh coverage-reporting run (the smoke driver resets per
/// `rpc_command` target invocation, not per fuzz input, so it reports
/// how many commands of each shape the whole corpus + sweep produced).
pub fn reset_coverage() {
    COVERAGE.with(|c| c.borrow_mut().clear());
}

/// A sorted `(variant name, times generated)` snapshot since the last
/// [`reset_coverage`].
pub fn coverage_snapshot() -> BTreeMap<&'static str, usize> {
    COVERAGE.with(|c| c.borrow().clone())
}

fn record_coverage(cmd: &Command) {
    let name = classify_variant(cmd).name;
    COVERAGE.with(|c| *c.borrow_mut().entry(name).or_insert(0) += 1);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bridge::Event;

    /// Issue #261 — apply a [`Scenario`]'s seed bytes through the REAL
    /// `gen_seed_text` / `gen_command_sequence` decode path (proving the
    /// committed corpus file, once regenerated, still decodes to this
    /// exact scenario) and then through a real headless
    /// `engine_wasm::Engine` (proving the ENGINE survives it, not just the
    /// generator) — a decode alone isn't enough for the #115/#116/#117
    /// regressions, which are all about what the engine does when it
    /// actually receives the sequence. Returns every event, in order, so
    /// a test can inspect any command's result — usually the last one.
    fn apply_scenario(scenario: Scenario) -> (engine_wasm::Engine, Vec<Event>) {
        let bytes = scenario.seed_bytes();
        let mut u = Unstructured::new(&bytes);
        let seed_text = gen_seed_text(&mut u);
        let cmds = gen_command_sequence(&mut u, 64);
        let mut engine =
            engine_wasm::Engine::new_headless(engine::DocumentTree::from_text(&seed_text));
        let mut events = Vec::with_capacity(cmds.len());
        for cmd in cmds {
            events.push(engine.apply_sync(cmd));
        }
        (engine, events)
    }

    /// Issue #115/#261 (`repro_115_1`) — `DeleteRange` whose ends land
    /// inside a multi-byte scalar used to panic
    /// (`assertion failed: self.is_char_boundary(idx)`). The fix floors
    /// both ends to the nearest char boundary at or before the wire
    /// offset (offsets 1 and 5 both floor into the boundary set
    /// {0, 2, 4, 6} of "ببب") instead of panicking or rejecting, so the
    /// command must SUCCEED with the floored range, never error.
    #[test]
    fn text_range_char_boundary_delete_range_snaps_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TextRangeCharBoundaryDeleteRange);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 0 && range.end.offset == 0
            ),
            "DeleteRange across a mid-scalar range must snap-and-succeed \
             at the floored boundary (0), not error or panic: {:?}",
            events.last()
        );
    }

    /// Issue #115/#261 (`repro_115_2`) — `ReplaceRange` landing inside a
    /// combining mark (boundary set {0, 1, 3, 5, 7}; offsets 2 and 6 both
    /// floor to 1 and 5).
    #[test]
    fn text_range_char_boundary_replace_range_snaps_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TextRangeCharBoundaryReplaceRange);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 2 && range.end.offset == 2
            ),
            "ReplaceRange across a mid-mark range must snap-and-succeed, \
             caret landing right after the inserted text: {:?}",
            events.last()
        );
    }

    /// Issue #115/#261 (`repro_115_3`) — `SplitParagraph` at an explicit
    /// `at` landing inside an emoji scalar (boundary set {0, 4, 8};
    /// offset 2 floors to 0).
    #[test]
    fn text_range_char_boundary_split_paragraph_snaps_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TextRangeCharBoundarySplitParagraph);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 0 && range.end.offset == 0
            ),
            "SplitParagraph at a mid-scalar position must snap-and-succeed, \
             landing the caret at the start of the new paragraph: {:?}",
            events.last()
        );
    }

    /// Issue #115/#261 (`repro_115_4`) — `ApplyFormatting { range:
    /// Some(_) }` whose ends land inside a multi-byte scalar (boundary set
    /// {0, 2, 4, 6, 8}; offsets 1 and 7 floor to 0 and 6). With no active
    /// selection this returns `FormattingChanged` (not `SelectionChanged`
    /// — see `apply_formatting`'s Phase-1 harness branch), carrying the
    /// FLOORED range back.
    #[test]
    fn text_range_char_boundary_apply_formatting_snaps_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TextRangeCharBoundaryApplyFormatting);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::FormattingChanged { range, .. })
                    if range.start.offset == 0 && range.end.offset == 6
            ),
            "ApplyFormatting across a mid-scalar range must snap-and-succeed \
             at the floored range (0, 6), not error or panic: {:?}",
            events.last()
        );
    }

    /// Issue #115/#261 (`repro_115_5`) — the INTERACTIVE `InsertText {
    /// at: Some(_) }` path, which validates through `clamp_pos` rather
    /// than `resolve_edit_pos` (a distinct code path from the explicit-
    /// range commands above). Offset 3 floors into "بببب"'s boundary set
    /// {0, 2, 4, 6, 8} to 2; the inserted "X" then lands the caret at 3.
    #[test]
    fn text_range_char_boundary_insert_text_snaps_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TextRangeCharBoundaryInsertText);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 3 && range.end.offset == 3
            ),
            "interactive InsertText at a mid-scalar position must snap via \
             clamp_pos and succeed, not error or panic: {:?}",
            events.last()
        );
    }

    /// Issue #115/#261 (`repro_115_composition_overlay`) — `BeginComposition`
    /// stores its `at` VERBATIM (issue #64), so a mid-scalar composition
    /// anchor only gets caught at commit time, through
    /// `do_insert_text_interactive`'s `clamp_pos` — previously the IME
    /// preview cut Arabic mid-scalar here. Same expected landing offset
    /// (3) as the plain interactive-insert scenario above, reached via
    /// `EndComposition { commit: true }` instead.
    #[test]
    fn text_range_char_boundary_composition_commit_snaps_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TextRangeCharBoundaryCompositionCommit);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 3 && range.end.offset == 3
            ),
            "committing a composition anchored mid-scalar must snap via \
             clamp_pos and succeed, not error or panic: {:?}",
            events.last()
        );
    }

    /// Issue #116/#261 (`repro_116_1`) — `MergeCells` addressing a
    /// row/column rectangle past a 1×1 table's actual shape used to index
    /// an `im::Vector` out of bounds. `resolve_table_target` must reject
    /// it with a typed `Event::Error`, never panic.
    #[test]
    fn table_merge_cells_out_of_range_errors_instead_of_panicking() {
        let (engine, events) = apply_scenario(Scenario::TableMergeCellsOutOfRange);
        assert!(engine.selection_is_valid());
        assert!(
            matches!(
                events.last(),
                Some(Event::Error { message, .. }) if message.contains("MergeCells")
            ),
            "MergeCells past the table's shape must return a typed Error \
             naming the command, not panic: {:?}",
            events.last()
        );
    }

    /// Issue #471 (`repro_471_merge_crosses_merge`) - a rectangle that only
    /// partly covers an existing merge is refused (`UnsupportedHere`,
    /// nothing changes); one that encloses it absorbs it. The table stays
    /// square throughout.
    #[test]
    fn table_merge_crossing_a_merge_is_refused_and_enclosing_one_absorbs_it() {
        let (engine, events) = apply_scenario(Scenario::TableMergeCrossesMerge);
        assert_eq!(events.len(), 4, "{events:?}");
        assert!(
            matches!(
                &events[2],
                Event::Error {
                    kind: Some(bridge::ErrorKind::UnsupportedHere),
                    message,
                    ..
                } if message.contains("MergeCells")
            ),
            "the crossing merge is refused: {:?}",
            events[2]
        );
        assert!(
            matches!(events[3], Event::SelectionChanged { .. }),
            "the enclosing merge is applied: {:?}",
            events[3]
        );
        assert_eq!(
            engine.ragged_table_rows_for_fuzzing(),
            0,
            "every row's span sum equals the grid width"
        );
    }

    /// Issue #499 (`repro_499_nav_expansion_stalled`) - every command
    /// returns (the final `MoveCaret` used to never return), and the
    /// move extends the selection: the anchor stays, the caret moves.
    #[test]
    fn nav_expansion_over_a_stalled_band_returns() {
        let (engine, events) = apply_scenario(Scenario::NavExpansionStalled);
        assert_eq!(events.len(), 6, "{events:?}");
        assert!(
            matches!(events[3], Event::SelectionChanged { .. }),
            "the table is inserted: {:?}",
            events[3]
        );
        assert!(
            matches!(events[5], Event::SelectionChanged { .. }),
            "Shift+Left answers: {:?}",
            events[5]
        );
        assert!(engine.selection_is_valid());
    }

    /// Issue #374 (`repro_374_range_commands_huge_block_index`) - every
    /// range command of the 2026-10-09 timeout reproducers answers, and
    /// promptly: each one's sibling loop is clipped to the blocks that
    /// exist (`existing_siblings`), so the whole sequence is a handful of
    /// paragraph visits. The watchdog is a backstop with a budget no load
    /// can reach (the unclipped loops took minutes); the work bound itself
    /// is pinned in `engine`'s `hostile_sibling_spans_cost_at_most_the_container`.
    #[test]
    fn range_commands_with_huge_block_indices_return() {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (engine, events) = apply_scenario(Scenario::RangeCommandsHugeBlockIndex);
            let _ = tx.send((events.len(), engine.selection_is_valid()));
        });
        let (n, valid) = rx
            .recv_timeout(std::time::Duration::from_secs(300))
            .expect("the #374 sequence returns");
        assert_eq!(n, 10);
        assert!(valid);
    }

    /// Issues #378 / #652 (`repro_378_nest_tables_past_the_bound`) - the
    /// paste and the `InsertTable` tower keep the model's nesting bound
    /// (the fuzz invariant `check_invariants_for_fuzzing` includes it);
    /// the text is pinned by engine-wasm `nesting_door_tests`.
    #[test]
    fn nesting_tables_past_the_bound_by_command_keeps_the_bound() {
        let (engine, events) = apply_scenario(Scenario::NestTablesPastTheBound);
        assert_eq!(events.len(), 41);
        assert!(
            !matches!(events[0], Event::Error { .. }),
            "the paste lands: {:?}",
            events[0]
        );
        engine
            .check_invariants_for_fuzzing()
            .expect("the nesting bound holds");
    }

    /// Issue #512 (`repro_512_insert_field_offset_max`) - every command of
    /// the sequence answers instead of overflowing: the missing blocks are
    /// refused `NotInParagraph` (nothing applied), a real paragraph with a
    /// `u32::MAX` offset takes the field / note at its end.
    #[test]
    fn insert_field_at_u32_max_is_refused_or_snapped_never_an_overflow() {
        let (engine, events) = apply_scenario(Scenario::InsertFieldOffsetMax);
        assert_eq!(events.len(), 7, "{events:?}");
        assert!(
            matches!(events[0], Event::SelectionChanged { .. }),
            "{:?}",
            events[0]
        );
        let refused = [
            "INSERT_FIELD",
            "INSERT_FIELD",
            "INSERT_FIELD",
            "INSERT_SECTION_BREAK",
        ];
        for (i, name) in refused.into_iter().enumerate().map(|(i, n)| (i + 1, n)) {
            assert!(
                matches!(
                    &events[i],
                    Event::Error {
                        kind: Some(bridge::ErrorKind::NotInParagraph),
                        command: Some(c),
                        ..
                    } if c == name
                ),
                "step {i} is refused: {:?}",
                events[i]
            );
        }
        assert!(
            matches!(events[5], Event::SelectionChanged { .. }),
            "the field in a real paragraph lands: {:?}",
            events[5]
        );
        assert!(
            matches!(events[6], Event::SelectionChanged { .. }),
            "the footnote in a real paragraph lands: {:?}",
            events[6]
        );
        assert!(engine.selection_is_valid());
        assert_eq!(
            engine.check_invariants_for_fuzzing(),
            Ok(()),
            "the session still holds the engine invariants"
        );
    }

    /// Issue #592 (`repro_592_paste_html_entity_multibyte`) — `PasteHtml`
    /// with an `&` in front of multi-byte text answers a normal edit
    /// instead of slicing its 12-byte entity window inside a scalar (a
    /// `str` slice panic, an engine trap in the shipped wasm). Every paste
    /// lands as one inline paragraph at the caret, so the caret ends
    /// after the sum of the pasted texts' bytes (`&amp;` decoded to `&`).
    #[test]
    fn paste_html_entity_before_multibyte_text_is_a_normal_edit() {
        let (engine, events) = apply_scenario(Scenario::PasteHtmlEntityBeforeMultibyte);
        assert_eq!(events.len(), 4, "{events:?}");
        let arabic = "\u{634}\u{631}\u{643}\u{629} \u{627}\u{644}\u{639}\u{631}\u{628}";
        let landed = [
            "\u{4c8}http&/ZZZZZseaA\u{113}".len(),
            format!("R&{arabic}").len(),
            format!("AT&T{arabic}").len(),
            "x".len(),
        ];
        let mut caret = 0;
        for (i, (evt, len)) in events.iter().zip(landed).enumerate() {
            caret += len as u32;
            assert!(
                matches!(
                    evt,
                    Event::SelectionChanged { range, .. }
                        if range.start.offset == caret && range.end.offset == caret
                ),
                "step {i} pastes its text and leaves the caret at {caret}: {evt:?}"
            );
        }
        assert!(engine.selection_is_valid());
        assert_eq!(
            engine.check_invariants_for_fuzzing(),
            Ok(()),
            "the session still holds the engine invariants"
        );
    }

    /// Issue #599 (`repro_599_paste_html_nbsp`) - every `&nbsp;` of the
    /// pasted shapes lands as its own U+00A0 (3 + 4 + the cell's 1 + the
    /// three spellings' 3 = 11), none collapsed into an ASCII space and no
    /// `&nbsp;`-only cell dropped. The blank line is Word's
    /// `<o:p>&nbsp;</o:p>`, the mark of a paragraph without text (issue
    /// #1042): the paragraph lands and holds nothing.
    #[test]
    fn paste_html_nbsp_lands_every_no_break_space() {
        let (mut engine, events) = apply_scenario(Scenario::PasteHtmlNbsp);
        assert_eq!(events.len(), 4, "{events:?}");
        for evt in &events {
            assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        }
        /* The saved `.docx` read back: its text covers the table cell too
        (the clipboard's plain flavour of a selection leaves tables out). */
        let Event::DocumentSaved { bytes, .. } = engine.apply_sync(Command::SaveDocx) else {
            panic!("the document saves");
        };
        let plain = format_docx::read_docx(&bytes)
            .expect("the save re-reads")
            .document
            .to_plain_text();
        assert_eq!(plain.matches('\u{a0}').count(), 11, "{plain:?}");
        assert!(plain.contains("a\u{a0}\u{a0}\u{a0}b"), "{plain:?}");
        assert!(
            plain.contains("\u{a0}\u{a0}\u{a0}\u{a0}indented"),
            "{plain:?}"
        );
        assert!(plain.contains("\u{a0}\u{a0}\u{a0} z"), "{plain:?}");
        assert!(engine.selection_is_valid());
        assert_eq!(
            engine.check_invariants_for_fuzzing(),
            Ok(()),
            "the session still holds the engine invariants"
        );
    }

    /// Issue #117/#261 (`repro_117_1`) — `SetSelection` with a wildly
    /// out-of-range range/caret, including a path (`top(5)`) naming a
    /// block that doesn't exist in a one-paragraph document. Every field
    /// must clamp through `clamp_pos` — same as every other selection
    /// path — landing the whole selection at the document end (offset 5,
    /// `"hello".len()`).
    #[test]
    fn selection_clamp_out_of_range_snaps_instead_of_leaving_garbage() {
        let (engine, events) = apply_scenario(Scenario::SelectionClampOutOfRange);
        assert!(
            engine.selection_is_valid(),
            "issue #117 — SetSelection must never leave an out-of-bounds \
             selection, even momentarily"
        );
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 5 && range.end.offset == 5
            ),
            "SetSelection with wildly out-of-range fields must clamp to \
             the document end, not error or panic: {:?}",
            events.last()
        );
    }

    /// Issue #117/#261 (`repro_117_undo_repaint_error`) — a VALID
    /// selection at the end of the document, then `Undo` reverts the very
    /// edit that selection addressed. `do_undo` must re-clamp the
    /// selection into the RESTORED (now-empty) document before the
    /// repaint runs, landing at offset 0 — not leave a stale selection
    /// dangling for a later command to "self-heal".
    #[test]
    fn selection_reclamps_after_undo_reverts_its_own_edit() {
        let (engine, events) = apply_scenario(Scenario::SelectionClampAfterUndo);
        assert!(
            engine.selection_is_valid(),
            "issue #117 — Undo must re-clamp the selection into the \
             restored document before repainting, not leave it stale"
        );
        assert!(
            matches!(
                events.last(),
                Some(Event::SelectionChanged { range, .. })
                    if range.start.offset == 0 && range.end.offset == 0
            ),
            "Undo reverting the edit a selection addressed must re-clamp \
             that selection into the restored (now-empty) paragraph: {:?}",
            events.last()
        );
    }

    /// Issues #186 / #187 — the committed corpus seeds
    /// `repro_186_nan_zoom` / `repro_186_nan_device_scale` /
    /// `repro_187_bad_render_date` (`fuzz/corpus/rpc_command/`) must keep
    /// deterministically reproducing the scenario each was found for.
    /// `Unstructured` decoding is a pure function of the generator code +
    /// the bytes, so this is exact, not probabilistic — a change to the
    /// generator that stops hitting one of these branches is a real
    /// regression in fuzz coverage of the #186/#187 fix, not just an
    /// unlucky seed.
    ///
    /// Issue #229 — these seeds are now [`Scenario`]'s `seed_bytes()`
    /// output (see its doc comment), so this test exercises the SAME real
    /// decoding path (`gen_seed_text` then `gen_command_sequence`) the
    /// fuzz target itself uses, rather than a shortcut. Byte-for-byte
    /// staleness against the builder is a separate, narrower test below
    /// (`committed_seed_bytes_match_scenario_builder`).
    #[test]
    fn issue_186_187_corpus_seeds_reproduce_their_scenarios() {
        let read = |name: &str| {
            std::fs::read(
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("corpus/rpc_command")
                    .join(name),
            )
            .unwrap_or_else(|e| panic!("missing seed corpus file {name}: {e}"))
        };
        let gen_cmds = |bytes: &[u8]| {
            let mut u = Unstructured::new(bytes);
            let _ = gen_seed_text(&mut u);
            gen_command_sequence(&mut u, 64)
        };

        let nan_zoom = gen_cmds(&read("repro_186_nan_zoom"));
        assert!(
            nan_zoom
                .iter()
                .any(|c| matches!(c, Command::SetZoom { scale } if !scale.is_finite())),
            "repro_186_nan_zoom must still generate a non-finite SetZoom"
        );

        let nan_device_scale = gen_cmds(&read("repro_186_nan_device_scale"));
        assert!(
            nan_device_scale
                .iter()
                .any(|c| matches!(c, Command::SetDeviceScale { scale } if !scale.is_finite())),
            "repro_186_nan_device_scale must still generate a non-finite SetDeviceScale"
        );

        let bad_date = gen_cmds(&read("repro_187_bad_render_date"));
        assert!(
            bad_date.iter().any(|c| matches!(
                c,
                Command::SetRenderDate { year, month, day, hour, minute, second, .. }
                    if engine::validate_render_date(*year, *month, *day, *hour, *minute, *second)
                        .is_err()
            )),
            "repro_187_bad_render_date must still generate an invalid SetRenderDate"
        );
    }

    /// Issue #407 — the poison pass reaches every float shape the bridge
    /// has (top-level, nested struct, `Option<f32>`, sequence element,
    /// `f64`, a nested `log_tail` command), and the engine refuses every
    /// poisoned command with the typed `InvalidArgument`.
    #[test]
    fn poison_one_float_reaches_every_float_shape_and_the_engine_refuses_it() {
        use bridge::{
            BridgeParaPropertiesPatch, BridgeStyleProperties, BridgeTabKind, BridgeTabStop, Point,
            Rect,
        };
        let at = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let cmds = vec![
            Command::SetZoom { scale: 1.0 },
            Command::Tick { now_ms: 5.0 },
            Command::SetPageMargins {
                at: Some(at.clone()),
                top_pt: 72.0,
                right_pt: 72.0,
                bottom_pt: 72.0,
                left_pt: 72.0,
            },
            Command::SetTabStops {
                range: Some(LogicalRange {
                    start: at.clone(),
                    end: at.clone(),
                }),
                stops: vec![BridgeTabStop {
                    position_pt: 36.0,
                    kind: BridgeTabKind::Left,
                    leader: None,
                }],
            },
            Command::RequestPaint {
                viewport: Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 10.0,
                    h: 10.0,
                },
                dirty: None,
            },
            Command::HitTest {
                at: Point { x: 1.0, y: 2.0 },
            },
            Command::ModifyStyle {
                style_id: "Normal".into(),
                properties: BridgeStyleProperties {
                    para_props: Some(BridgeParaPropertiesPatch {
                        line_spacing_multiplier: Some(1.5),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            },
        ];
        for cmd in cmds {
            /* Every byte value picks some float and some bad value; try a
            spread so each command's every float gets hit at least once. */
            let mut hit = std::collections::BTreeSet::new();
            for seed in 0u8..=255 {
                let data = [seed, seed.wrapping_mul(7), 3];
                let mut u = Unstructured::new(&data);
                let poisoned = poison_one_float(&mut u, cmd.clone());
                let bad = poisoned
                    .first_non_finite()
                    .unwrap_or_else(|| panic!("{cmd:?} was not poisoned: {poisoned:?}"));
                hit.insert(bad.field.clone());
                let mut engine =
                    engine_wasm::Engine::new_headless(engine::DocumentTree::from_text("x"));
                let evt = engine.apply_sync(poisoned);
                assert!(
                    matches!(
                        evt,
                        Event::Error {
                            kind: Some(bridge::ErrorKind::InvalidArgument),
                            ..
                        }
                    ),
                    "{evt:?}"
                );
            }
            assert!(!hit.is_empty());
        }

        /* A command with no float comes back unchanged. */
        let text = Command::InsertText {
            at: None,
            text: "abc".into(),
        };
        let mut u = Unstructured::new(&[1, 2, 3]);
        let same = poison_one_float(&mut u, text.clone());
        assert_eq!(format!("{same:?}"), format!("{text:?}"));

        /* The recovery tail is reachable too, and the guard leaves the
        Recover itself alone (each replayed command meets it). */
        let recover = Command::Recover {
            snapshot: Vec::new(),
            log_tail: vec![Command::SetZoom { scale: 2.0 }],
            renderer_downgrade: None,
            package: None,
        };
        let mut u = Unstructured::new(&[0, 0]);
        let poisoned = poison_one_float(&mut u, recover);
        let Command::Recover { log_tail, .. } = &poisoned else {
            panic!("{poisoned:?}");
        };
        assert!(matches!(log_tail[0], Command::SetZoom { scale } if !scale.is_finite()));
        assert_eq!(poisoned.first_non_finite(), None);
    }

    /// Issue #407 — every committed `rpc_command` corpus seed (and a sweep
    /// of pseudo-random inputs) still runs through `run_rpc_command`, whose
    /// non-finite-is-refused invariant now holds for poisoned commands.
    #[test]
    fn poisoned_sequences_satisfy_the_rpc_invariants() {
        let mut state: u32 = 0x4071_0407;
        let mut poisoned = 0usize;
        for _ in 0..64 {
            let data: Vec<u8> = (0..96)
                .map(|_| {
                    state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (state >> 24) as u8
                })
                .collect();
            let mut u = Unstructured::new(&data);
            let _ = gen_seed_text(&mut u);
            poisoned += gen_command_sequence(&mut u, 16)
                .iter()
                .filter(|c| c.first_non_finite().is_some())
                .count();
            crate::run_rpc_command(&data);
        }
        assert!(
            poisoned > 0,
            "the sweep never produced a non-finite command"
        );
    }

    /// Issue #229 — the committed #186/#187 regression seeds are DERIVED
    /// artifacts of `Scenario::seed_bytes()`, not hand-maintained raw
    /// bytes. A future change to `gen_seed_text`'s pool selection,
    /// `gen_command_sequence`'s bucket dispatch, or the scenario fast path
    /// itself would change what bytes each scenario needs; this test
    /// fails LOUDLY (a byte diff) the moment that happens, instead of the
    /// seed silently no longer reproducing its scenario — #229's own root
    /// cause. Fix with the one command named in `Scenario`'s doc comment:
    /// `cargo run --manifest-path fuzz/Cargo.toml --example regen-seeds`.
    #[test]
    fn committed_seed_bytes_match_scenario_builder() {
        for scenario in Scenario::ALL {
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("corpus/rpc_command")
                .join(scenario.corpus_file());
            let committed = std::fs::read(&path)
                .unwrap_or_else(|e| panic!("missing seed corpus file {}: {e}", path.display()));
            let built = scenario.seed_bytes();
            assert_eq!(
                committed,
                built,
                "{} is stale — regenerate with `cargo run --manifest-path \
                 fuzz/Cargo.toml --example regen-seeds` (see Scenario's doc comment \
                 in src/command_gen.rs)",
                scenario.corpus_file()
            );
        }
    }

    /// Issue #177 acceptance: "exhaustiveness test green". The real
    /// enforcement is `classify_variant`'s match having no wildcard arm
    /// (a compile-time property — see the module doc comment above);
    /// this test exists so the audit is discoverable from `cargo test`
    /// and so CI has an explicit, named green/red signal for it rather
    /// than relying on someone noticing a build failure was THIS check.
    #[test]
    fn command_variant_classification_is_exhaustive() {
        // Spot-check a few variants on both sides of the #177 sweep —
        // pre-existing curated variants, the three the issue named
        // explicitly, and a sample that stays blind-only by design
        // (lifecycle / telemetry / read-only query commands the
        // curated generators have no reason to target).
        assert!(!classify_variant(&Command::Ping).curated);
        assert!(
            classify_variant(&Command::SetTableProperties {
                table_path: BlockPath::top(0),
                patch: TablePropertiesPatch::default(),
            })
            .curated
        );
        assert!(
            classify_variant(&Command::InsertTextBox {
                at: Some(LogicalPos {
                    path: BlockPath::top(0),
                    offset: 0,
                }),
                width_emu: 0,
                height_emu: 0,
            })
            .curated
        );
        assert!(
            classify_variant(&Command::MoveImage {
                path: BlockPath::top(0),
                at: 0,
                offset_h_emu: 0,
                offset_v_emu: 0,
                story: Vec::new(),
            })
            .curated
        );
        assert!(classify_variant(&Command::SetZoom { scale: 1.0 }).curated);
        assert!(classify_variant(&Command::SetDeviceScale { scale: 1.0 }).curated);
        assert!(
            classify_variant(&Command::SetRenderDate {
                year: 2026,
                month: 1,
                day: 1,
                hour: None,
                minute: None,
                second: None,
                utc_offset: None,
            })
            .curated
        );
    }

    /// A generated sequence's coverage snapshot only ever names variants
    /// `classify_variant` actually knows about (i.e. `record_coverage`
    /// and `gen_command_sequence` agree on classification) and reports a
    /// nonzero count for at least one curated #177 variant across a
    /// reasonably long, entropy-rich run.
    #[test]
    fn coverage_snapshot_tracks_generated_variants() {
        reset_coverage();
        let mut bytes = Vec::new();
        // A long, varied deterministic byte stream — enough entropy for
        // `gen_command_sequence` to explore every bucket many times over.
        for i in 0..8000u32 {
            bytes.push((i.wrapping_mul(2654435761) >> 8) as u8);
        }
        let mut u = Unstructured::new(&bytes);
        let _ = gen_command_sequence(&mut u, 64);
        let snap = coverage_snapshot();
        assert!(!snap.is_empty(), "a long run should generate something");
        for name in snap.keys() {
            // Every reported name must be a real variant name — i.e. it
            // came from `classify_variant`, not some other source.
            assert!(
                ALL_VARIANT_NAMES.contains(name),
                "coverage reported an unclassified variant name: {name}"
            );
        }
    }

    /// Issue #209 — `ALL_VARIANT_NAMES` is generated by the
    /// `classify_variants!` macro from the exact same list that defines
    /// `classify_variant`'s match (see its doc comment above), so a variant
    /// rename or count change can no longer silently desync the two the way
    /// a hand-maintained mirror list could. This test pins the properties
    /// that make the generated list trustworthy as `classify_variant`'s
    /// coverage: every name is unique, and the count matches the number of
    /// arms the match actually has today — since that match has no
    /// wildcard arm (issue #177), the count *is* the full `Command` variant
    /// count, so this also doubles as a tripwire for "a variant landed
    /// without anyone updating this test".
    #[test]
    fn all_variant_names_equals_classifier_coverage() {
        let mut seen = std::collections::BTreeSet::new();
        for name in ALL_VARIANT_NAMES {
            assert!(
                seen.insert(*name),
                "duplicate variant name in ALL_VARIANT_NAMES: {name}"
            );
        }
        const EXPECTED_VARIANT_COUNT: usize = 215;
        assert_eq!(
            ALL_VARIANT_NAMES.len(),
            EXPECTED_VARIANT_COUNT,
            "classify_variant's no-wildcard match covers exactly this many \
             Command variants today (crates/bridge/src/command.rs); update \
             EXPECTED_VARIANT_COUNT here (and the curated flags of any new \
             variant in the classify_variants! call above) when that enum \
             gains or loses a variant"
        );
        /* Issue #342 — `bridge::CommandKind` (generated by `bridge::meta`'s
        own no-wildcard list) must name exactly the same variants in the
        same declaration order, so the fuzz classification and the
        command metadata can never cover different sets. */
        let bridge_names: Vec<&str> = bridge::CommandKind::ALL.iter().map(|k| k.name()).collect();
        assert_eq!(
            ALL_VARIANT_NAMES,
            bridge_names.as_slice(),
            "classify_variants! and bridge::meta's command_meta! list must \
             agree variant-for-variant, in declaration order"
        );
    }
}
