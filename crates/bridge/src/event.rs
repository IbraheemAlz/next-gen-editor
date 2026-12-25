//! `Event` — messages the engine emits back to the TypeScript client.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::command::{
    BorderEdges, BridgeCellBorders, BridgeDropCap, BridgeTabStop, FontSlot, HeaderFooterArea,
    LineNumberRestart, ListFormat, ListKind, ListScheme, NoteNumbering, PageBorderPages,
    PageOrientation, PageVerticalAlignment,
};
use crate::common::{
    Alignment, BlockPath, BridgeColumn, BridgePageMarks, ChartData, Color, ControlState, Direction,
    DocFormat, FontPriority, ImageRect, LogicalPos, LogicalRange, PictureDetails, Rect,
    RendererDowngrade, Script, SelectionKind, TextAttrs,
};
use crate::password::FilePasswordState;
use crate::review::{ChangeBar, MarkupView};

/// `serde(default)` for the user-zoom fields: an absent value means the
/// engine's cold default (100 %), never `0.0`.
fn default_zoom() -> f32 {
    1.0
}

/// `serde(default)` for `SelectionChanged.caret_font_slot`: a producer that
/// predates issue #423 reported the Latin read-back.
fn default_caret_font_slot() -> FontSlot {
    FontSlot::Latin
}

/// An event emitted by the engine. Serialized internally-tagged
/// (`{ "type": "PAINTED", ... }`).
///
/// `SelectionChanged` carries the whole toolbar read-back surface and
/// dwarfs the other variants; events are transient, one-at-a-time RPC
/// payloads, so the size skew is irrelevant (same stance as
/// `engine::Block`).
#[allow(clippy::large_enum_variant)]
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[tsify(into_wasm_abi, from_wasm_abi)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Event {
    // ===================================================================
    // Phase 1 PoC events.
    // TODO: Deprecate in Phase 3 — superseded by the §5 schema below. Kept
    // now so the visual-diff goldens and test harnesses stay 100% green.
    // ===================================================================
    Pong,
    Log {
        message: String,
    },
    FontLoaded {
        id: String,
        metrics: FontMetrics,
        /// Issue #329 — the font substitutions the OPEN document's layout
        /// makes now that this face is loaded (a newly loaded substitute
        /// can start serving a family the document names). Additive:
        /// skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        substituted: Vec<FontSubstitution>,
        /// Issue #1307 — what the file says of itself; absent for a font that
        /// was taken away.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        face: Option<LoadedFace>,
    },
    GlyphPainted {
        font_id: String,
        ch: String,
        advance_width: f32,
        ascent: f32,
        glyph_width: u32,
        glyph_height: u32,
    },
    ShapedAndPainted {
        font_id: String,
        text: String,
        direction: String,
        glyph_count: u32,
        total_advance: f32,
        ascent: f32,
        glyph_ids: Vec<u32>,
    },
    PageRendered {
        page_width: f32,
        page_height: f32,
        line_count: u32,
        glyph_count: u32,
    },
    TextInserted {
        paragraph_count: u32,
        can_undo: bool,
        can_redo: bool,
        undo_depth: u32,
    },
    UndoStateChanged {
        can_undo: bool,
        can_redo: bool,
        /// [`Event::SelectionChanged`]'s `undo_depth`.
        undo_depth: u32,
    },
    DocumentLoaded {
        paragraph_count: u32,
        /// Issue #329 — the font substitutions the opened document's
        /// layout makes: every (family, script slot) it names that the
        /// engine does not have and a substitution row serves with a
        /// loaded face. Additive: skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        substituted: Vec<FontSubstitution>,
        /// Issue #406 — the reader's non-fatal diagnostics for the package
        /// just opened (`format_docx::DocxWarning`, coalesced: identical
        /// warnings ride one entry with a `count`). Non-empty means the
        /// file opened DEGRADED — a clamped page margin, a measure that
        /// was ignored, a part read through namespace normalisation (which
        /// costs that part's byte preservation), a field closed early, … —
        /// and the shell must say so (`@nge/core` `openWarnings()`).
        /// Additive: skipped on the wire when empty (every clean open, the
        /// `.txt` / `.html` opens and the Phase-1 `LoadDocx` harness keep
        /// the pre-#406 `{ type, paragraph_count }` shape), and a pre-#406
        /// payload decodes with no warnings.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        warnings: Vec<ReadWarning>,
    },
    DocumentSaved {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        bytes: Vec<u8>,
        size: u32,
        /// Issue #485 - the writer's best-effort decisions for this save
        /// (`format_docx::WriteNote`, coalesced to one entry per kind):
        /// characters XML cannot carry that were written as U+FFFD,
        /// stale markup written at a clamped position, a content control
        /// widened around a wrapper. Non-empty means the file was saved
        /// REPAIRED and the shell must say so (`@nge/core`
        /// `lastSaveNotes()`). Additive: skipped on the wire when empty
        /// (every clean save, the HTML / plain-text exports and the
        /// Phase-1 `SaveDocx` harness keep the pre-#485 `{ type, bytes,
        /// size }` shape), and a pre-#485 payload decodes with no notes.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        notes: Vec<SaveNote>,
        /// Issue #1193 - what the bytes are: which of Word's files, or an
        /// export. Whoever hands them out names the file after it. An older
        /// payload is a `.docx`.
        #[serde(default)]
        format: DocFormat,
    },
    Error {
        message: String,
        /// Issue #348 — a machine-readable class for errors the shell
        /// presents specifically (a refused document open); `None` for
        /// every other error. Additive: skipped on the wire when `None`,
        /// so the pre-#348 `{ type: "ERROR", message }` shape is unchanged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        kind: Option<ErrorKind>,
        /// Issue #469 — the wire name (`"APPLY_FORMATTING"`) of the
        /// command this error answers, stamped by the engine's
        /// dispatcher from `CommandMeta` so no consumer has to parse the
        /// `<CommandName>: ` message prefix. Additive: skipped when
        /// `None` (an error not tied to a dispatched command, or a
        /// pre-#469 payload).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        command: Option<String>,
    },

    // ===================================================================
    // Phase 2 schema — PHASE_2_BRIDGE_MEMORY.md §5.
    // ===================================================================
    /* Lifecycle */
    Ready {
        version: String,
        capabilities: EngineCapabilities,
    },
    /// Reply to `Command::Recover` (issue #85).
    Recovered {
        /// Replay-log commands that took effect on top of the base
        /// snapshot. Issue #712 — a command that answered an error and
        /// changed nothing is NOT counted (it used to be: every command
        /// handed to the engine was); a reply-stage error after a
        /// committed change (the replay has no layout to describe the new
        /// caret with) still counts. Every tail command is counted in
        /// exactly one of `applied_commands`, `refused_commands`,
        /// `layout_dependent_commands` and `skipped_commands`.
        applied_commands: u32,
        /// `true` when a base snapshot was decoded and restored; `false`
        /// when none was supplied or it was unreadable (the engine then
        /// recovered onto a fresh document from the tail alone).
        snapshot_restored: bool,
        /// Issue #66 — the renderer this engine instance actually paints
        /// with (`"vello"` / `"canvas2d"`), reported by the engine itself
        /// so the shell's `__renderer` never drifts from the truth after a
        /// post-trap respawn.
        renderer: String,
        /// Issue #97 — the user zoom fraction the recovered engine renders
        /// at (restored config + any replayed `SetZoom`; `1.0` when the
        /// engine came back cold). The shell re-syncs its zoom controls
        /// from this instead of trusting its pre-trap UI state.
        #[serde(default = "default_zoom")]
        zoom: f32,
        /// Issue #97 — the recovered boot device scale
        /// (`devicePixelRatio × 4/3`, before zoom); `None` when the engine
        /// came back cold with no layout config (the shell re-seeds it).
        #[serde(default)]
        #[tsify(optional)]
        device_scale: Option<f32>,
        /// Issue #99 — set when this generation was forced off its probed
        /// GPU backend after a crash loop (echo of
        /// `Command::Recover.renderer_downgrade`). `None` on an ordinary
        /// recovery.
        #[serde(default)]
        #[tsify(optional)]
        renderer_downgrade: Option<RendererDowngrade>,
        /// Issue #268 — the restored base snapshot named a retained source
        /// package (#134 / #212) that could not be re-attached (not
        /// supplied, mismatched or unreadable), and the replayed tail did
        /// not replace the document: the recovered session saves through
        /// the minimal-package writer, dropping the sibling parts. The
        /// shell uses it to prefer an older base that still has its
        /// package, and reports it when none does. `false` otherwise.
        #[serde(default)]
        package_lost: bool,
        /// Issue #503 - values the restored snapshot carried outside
        /// Word's font-size / page / paragraph limits (a `1e33` pt run, a
        /// `1e9` pt margin) that `Engine::restore` clamped into them: the
        /// command guards and the readers refuse or clamp those on their
        /// doors, and a snapshot is a door they never see. Counted for the
        /// current document (not once per undo step that shares the
        /// value). `0` for a snapshot the engine wrote itself. Issues #686
        /// / #679 — it also counts the byte offsets the restore repaired
        /// (a style span past its text or inside a character, an inline
        /// object off its U+FFFC — dropped —, a revision / link / field /
        /// comment anchor outside its paragraph) and the drawing / table /
        /// list measures it clamped.
        #[serde(default)]
        bounds_repaired: u32,
        /// Issue #503 - replayed log-tail commands the argument guards
        /// refused (`OutOfRange` / `InvalidArgument`: a size or point
        /// outside Word's limits, a non-finite number, forbidden text):
        /// skipped, never applied. Issue #712 — no longer also counted in
        /// `applied_commands`. `0` on an ordinary recovery.
        #[serde(default)]
        refused_commands: u32,
        /// Issue #708 — replayed commands that may change the document or
        /// the selection and whose effect needed the page LAYOUT the
        /// replay does not have (no layout config, no fonts): a pointer /
        /// geometry selection move logged raw by an older journal, a field
        /// update or table of contents that reads page numbers. Their
        /// replayed result may differ from the live session's (the caret
        /// where they left it, page numbers), so the shell reports a
        /// degraded recovery. `0` on an ordinary recovery: the journal
        /// records layout-dependent selection moves resolved. Issues #1427 /
        /// #1428 — an Undo or a Redo to a document the base snapshot does not
        /// hold counts here too, unless the session came back by itself.
        #[serde(default)]
        layout_dependent_commands: u32,
        /// Issue #712 — replayed commands that answered an error and
        /// changed nothing, other than the guard refusals
        /// (`refused_commands`) and the layout-dependent ones: the live
        /// session got the same refusal (the engine is deterministic and
        /// the journal logs every command whatever it answered), or a
        /// view-only command the replay has no layout for. Nothing is
        /// lost; the Dev HUD shows the count.
        #[serde(default)]
        skipped_commands: u32,
        /// Issue #906 — the recovered engine holds the session's document:
        /// the base snapshot restored, or a replayed open / load / close /
        /// start page took effect. Together with an absent `device_scale`
        /// it is the session of a document opened while the shell was still
        /// loading its fonts (nothing had given the engine a layout config
        /// yet): the shell then sends `SetLayoutConfig`, never the
        /// `RenderPage` start page, which would replace the document.
        #[serde(default)]
        document_restored: bool,
    },
    /// Reply to `Command::Snapshot` (issue #85): the versioned snapshot
    /// envelope (`engine::snapshot`, magic + format version + payload).
    Snapshot {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        bytes: Vec<u8>,
        /// Echo of `Command::Snapshot.seq` (0 when the caller passed none).
        seq: u64,
        /// `engine::snapshot::FORMAT_VERSION` the bytes were written with.
        format_version: u8,
        /// Issue #212 — set when the snapshot was taken with
        /// `Command::Snapshot.detach_package` and the session holds a
        /// retained source package: the content hash `bytes` records in
        /// its place (the key the caller stores the package under).
        #[serde(default)]
        #[tsify(optional)]
        package_hash: Option<String>,
        /// Issue #212 — the detached package itself (an `engine::snapshot`
        /// envelope of `engine::SourcePackage`), shipped only when the
        /// caller's `known_package_hash` did not match `package_hash`.
        #[serde(default, with = "serde_bytes")]
        #[tsify(type = "Uint8Array", optional)]
        package: Option<Vec<u8>>,
        /// Issue #1150 — with `Command::Snapshot.detach_parts`: the names of
        /// the pictures and the larger package parts that stand beside
        /// `bytes`, all of them, the stored ones too.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        parts: Vec<String>,
    },

    /* Document */
    /// File > New / Close left a blank document. Broadcast ahead of the reply
    /// to `CloseDocument`, a `SelectionChanged` no listener can tell from a
    /// click's.
    DocumentClosed,
    PdfExported {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        bytes: Vec<u8>,
        pages: u32,
        /// Issue #190 - what the exporter left out of the PDF
        /// (`format_pdf::PdfWarning`, coalesced to one entry per kind):
        /// pictures whose place stays blank, characters no font draws,
        /// pictures a PDF/UA reader learns nothing about. Non-empty means
        /// the PDF does NOT show the whole document and the shell must say
        /// so (`@nge/core` `lastExportNotes()`), for an export and a print
        /// alike. Additive: skipped on the wire when empty (every complete
        /// export keeps the pre-#190 `{ type, bytes, pages }` shape), and a
        /// pre-#190 payload decodes with no notes.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        notes: Vec<ExportNote>,
    },

    /* Rendering */
    Painted {
        dirty: Rect,
        version: u64,
        paint_ms: f32,
        /// Phase 6b — total height in layout pixels of the pages **already
        /// laid out**, including inter-page gaps. The TS shell sizes its
        /// canvas backing store to `estimated_document_height` (≥ this),
        /// but uses this value for `last_emitted_y` so a hit-test below
        /// it triggers a layout-extend request. `0.0` for harness paths
        /// that bypass pagination (Phase-1 `?test=` cases).
        document_height: f32,
        /// Phase 6b — number of paginated pages the renderer drew so far.
        page_count: u32,
        /// Issue #1475 — how many pages the document has, where that is known:
        /// a layout reached its end, and nothing but the scale has changed
        /// since. `page_count` may be less then. Additive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        total_pages: Option<u32>,
        /// Audit gap C.H1 — pagination state on this paint. `true` when
        /// every body block was consumed; `false` when the paginator
        /// stopped early under a `viewport_budget` so the scrollbar
        /// reflects the *estimated* document height, not the final one.
        /// The TS shell uses this to know whether more pages may
        /// materialize on scroll / `ExpandLayout`.
        is_full_layout: bool,
        /// Audit gap C.H1 — best-guess total document height in layout
        /// pixels at the current scale, including the inter-page gaps
        /// and an `AVG_PARAGRAPH_HEIGHT_PT` × `remaining_blocks` reserve
        /// for blocks that have not yet been laid out. `== document_height`
        /// once `is_full_layout` is `true`. Drives the scrollbar so it
        /// never jumps as background layout fills in the tail.
        estimated_document_height: f32,
        /// Issue #26 — absolute top offset of every laid-out page in
        /// document device px (page 0 sits at `0.0`; each next top adds
        /// the previous page's real height + the inter-page gap).
        /// Overlays and pointer math consume these instead of assuming
        /// uniform A4-portrait pages, so mixed-orientation sections
        /// stop drifting. Empty for harness paths that bypass
        /// pagination.
        page_tops: Vec<f32>,
        /// Issue #26 — per-page heights in device px, index-aligned
        /// with `page_tops`.
        page_heights: Vec<f32>,
        /// Issue #280 — per-page widths in device px, index-aligned
        /// with `page_tops`. The shell sizes every page card's CSS box
        /// from `page_widths` / `page_heights` (÷ its device-px-per-CSS-px
        /// ratio), so a zoom or a landscape section visibly resizes the
        /// page instead of only densifying a fixed A4 box. Additive;
        /// empty from pre-#280 producers (consumers fall back to A4).
        #[serde(default)]
        page_widths: Vec<f32>,
        /// Issue #44 — how many pictures `GetImageRects` can list now, laid
        /// out or not: those of the body and its text boxes, and those of
        /// the header, footer or note being edited (issue #853). Lets the
        /// shell skip that query entirely for the (common) document without
        /// pictures instead of paying an extra worker round-trip + geometry
        /// walk on every paint.
        image_count: u32,
        /// Phase 3 (#39) — per-page TOP margin in device px, index-aligned
        /// with `page_tops`. The shell's pointer pipeline gates the
        /// double-click-to-edit-header zone with
        /// `page_top ≤ y < page_top + margin`, exact for mixed-geometry
        /// sections (a caret-section read-back can't answer for an
        /// arbitrary page, and a mid-gesture worker round-trip would
        /// arrive after the click).
        page_margin_tops: Vec<f32>,
        /// Phase 3 (#39) — per-page BOTTOM margin in device px,
        /// index-aligned with `page_tops`; the footer-zone mirror of
        /// `page_margin_tops`.
        page_margin_bottoms: Vec<f32>,
        /// Issue #71 — per-page EFFECTIVE body-content top in device
        /// px, page-local, index-aligned with `page_tops`. Equals the
        /// top margin until a header band intrudes past it (band
        /// overflow pushes body content down); the shell's band-zone
        /// gate uses THESE instead of the raw margins so a tall header
        /// keeps its whole painted band double-clickable.
        page_content_tops: Vec<f32>,
        /// Issue #71 — per-page effective body-content BOTTOM (as a
        /// page-local Y, i.e. `height - effective_bottom_inset`),
        /// index-aligned with `page_tops`; the footer mirror of
        /// `page_content_tops`.
        page_content_bottoms: Vec<f32>,
        /// Issue #602 — where a drawing of a page's header or footer reaches
        /// into the body and is what a reader sees there: such a point belongs
        /// to that band, like one above `page_content_tops`. Additive; empty
        /// for nearly every document.
        #[serde(default)]
        band_drawings: Vec<BandDrawing>,
        /// Issue #87 — every degradation the layout self-defense applied
        /// while producing this paint (empty on a nominal paint). The
        /// pixels are on screen either way; this is how telemetry and QA
        /// learn that the paginator watchdog released a constraint, pinned
        /// a churning block, hit the page cap, or that an incremental band
        /// was demoted to a full reflow. Additive: consumers that ignore
        /// it see the same paint they always did.
        layout_degraded: Vec<LayoutDegraded>,
        /// Issue #194 — the engine's monotonic document-mutation counter
        /// at this paint: bumped once per command that changed the
        /// document (edits, undo/redo, loads), untouched by queries,
        /// selection and view commands. A consumer that sees it move
        /// knows the content changed (the worker broadcasts the
        /// accessibility delta off the same counter). Additive; `0` from
        /// a fresh engine.
        #[serde(default)]
        mutation_seq: u64,
    },

    /* Selection */
    SelectionChanged {
        range: LogicalRange,
        caret: Rect,
        direction: Direction,
        rects: Vec<Rect>,
        attrs_at_caret: TextAttrs,
        /// Effective alignment of the caret's paragraph — its own override, or
        /// the document default. With a pending (sticky) style armed this is
        /// unaffected; `attrs_at_caret` carries the pending overlay instead.
        /// Drives the toolbar's alignment picker (Backlog #9, #11).
        paragraph_alignment: Alignment,
        /// Issue #29 — the caret paragraph's `<w:pStyle>` id, `None`
        /// when detached. Drives the StylesDropdown active indicator so
        /// it reads back truthfully instead of trusting its last click.
        paragraph_style_id: Option<String>,
        /// Undo/redo availability — every interactive edit emits this event,
        /// so the toolbar stays reactive without polling (Phase 4 §11).
        can_undo: bool,
        can_redo: bool,
        /// Phase 5 PR 4 — selection flavour. `Linear` for classic text
        /// spans, `TableCells` when the caret is inside a table and the
        /// drag covered multiple cells. UI overlays inspect this to
        /// switch between text-span and cell-rect highlights.
        selection_kind: SelectionKind,
        /// Phase 9b — per-flag "mixed across the selection" bitmap. A flag
        /// is `true` when the underlying spans in `[range.start, range.end)`
        /// don't all agree (some bold + some not). The toolbar renders an
        /// **indeterminate** state for those buttons so a user can't
        /// mis-read the start position's value as the whole selection's.
        /// Always `false` on a collapsed caret (nothing to disagree over).
        attrs_mixed: AttrsMixed,
        /// Phase 9c — paragraph base direction (`<w:bidi>`) reflected as
        /// a tri-state for the toolbar LTR/RTL buttons. `Some(Ltr)` /
        /// `Some(Rtl)` when every paragraph in the range agrees on the
        /// EFFECTIVE direction (explicit `props.direction` if set, else
        /// first-strong inference, else the layout-config default).
        /// `None` when paragraphs disagree → toolbar renders both
        /// direction buttons as INDETERMINATE.
        paragraph_direction: Option<Direction>,
        /// Sprint 10 — page geometry of the section the caret sits in.
        /// Drives `PageSetupDialog` prefill (margin / orientation /
        /// columns). `None` when no section data is available (e.g. a
        /// fresh empty document still on the implicit-default A4).
        section_geometry: Option<BridgeSectionGeometry>,
        /// Sprint 10 — cell shading + per-edge borders for the active
        /// cell when the caret is inside a table. `None` outside any
        /// table — `CellPropertiesDialog` falls back to engine defaults.
        cell_properties: Option<BridgeCellProperties>,
        /// Sprint 11 (#13) — `<w:pPr><w:tabs>` custom tab stops of the
        /// paragraph under the caret. Empty when the paragraph
        /// inherits the default 0.5-inch grid. Drives the Ruler's
        /// tab-stop markers + their drag-edit handles.
        tab_stops: Vec<BridgeTabStop>,
        /// Sprint 15 (#13) — `<w:pPr><w:ind>` indentation of the
        /// paragraph under the caret, in layout pt. Lets the Ruler's
        /// indent handles READ BACK the active paragraph's values
        /// (so the markers jump to a 20 pt indent when the caret lands
        /// there) instead of always sitting at the leading edge, and
        /// lets a drag of one handle PRESERVE the others rather than
        /// zeroing them. `Default` (all-zero) when the caret has no
        /// addressable paragraph (defensive — same contract as
        /// `tab_stops` being empty).
        paragraph_indent: BridgeIndent,
        /// Issue #815 — the space before / after of the paragraphs the
        /// selection reaches (what the Spacing boxes show).
        #[serde(default)]
        paragraph_spacing: BridgeParagraphSpacing,
        /// Sprint 14 (#14) — current engine track-changes recording
        /// state. The UI binds `ReviewControls`'s Track-Changes
        /// toggle to this field instead of carrying local Solid
        /// state, so a `ToggleTrackChanges` issued by another tab,
        /// macro, or undo path stays in sync.
        is_tracking_changes: bool,
        /// Issue #38 — the number of entries the `UndoStack` holds
        /// (`UndoStack::depth`, bounded). Every interactive edit that
        /// starts a new undo step — paste, Enter, formatting, a selection
        /// delete, the first keystroke of a typing / Backspace burst —
        /// adds one; a keystroke that continues a burst amends the
        /// current step and leaves it unchanged (issue #774), as do
        /// Undo/Redo and every caret move. To learn that the DOCUMENT
        /// changed, read `document_revision` (the `TrackChangesSidebar`
        /// refetch key since #774).
        undo_depth: u32,
        /// Issue #42 — `<w:numPr><w:ilvl>` of the paragraph under the
        /// caret. `None` when the paragraph is not a list item. A
        /// read-back for the UI only: the Tab key is decided by the engine
        /// itself (`Command::TabKey`, issue #664), never from this mirror.
        list_ilvl: Option<u8>,
        /// Issue #863 — the kind of list every selected paragraph is in:
        /// what the list buttons show as pressed. Absent: none, or they
        /// differ.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        list_kind: Option<ListKind>,
        /// Issue #41 — the caret paragraph's `<w:pPr><w:pBdr>` per-edge
        /// borders, or `None` when the paragraph has no border set. Lets
        /// the paragraph border picker prefill each edge's style / width /
        /// colour from the live document (mirrors how `cell_properties`
        /// feeds the cell border editor) instead of always opening blank.
        paragraph_borders: Option<BridgeCellBorders>,
        /// Issue #657 — the edges where the selected paragraphs have other
        /// lines, or some have none. Absent: they agree, or there is one
        /// paragraph. One line at several distances from the text is no edge
        /// of these: its `space_pt` in `paragraph_borders` is absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        paragraph_borders_mixed: Option<BorderEdges>,
        /// Phase 3 (#39) — the active header/footer story, or `None` in
        /// body mode. While `Some`, `range`/`caret`/`rects` (and every
        /// caret-relative command) are expressed in STORY space — paths
        /// root at the story's paragraph list — while the geometry
        /// values stay absolute page device px, so the caret/selection
        /// overlays render unchanged. The shell dims the body, outlines
        /// the band on the anchor page, and gates non-story controls.
        editing_story: Option<BridgeStoryRef>,
        /// Issue #77 — `true` while the Alt+F9 field-code view is on.
        /// Fields then PAINT `{ INSTRUCTION }` codes instead of results;
        /// `caret` / `rects` are the pixel geometry of that code text,
        /// while `range` (like every `LogicalPos` on the wire) stays a
        /// SOURCE position.
        field_code_view: bool,
        /// Issue #77 — the field the selection addresses: the one the
        /// selection covers EXACTLY (a click inside a field selects it
        /// whole), else — for a collapsed caret — the field ending
        /// at the caret, else the one starting there. `None` otherwise.
        /// Drives the field-code editor + the "Update field" affordance.
        field_at_caret: Option<BridgeFieldRef>,
        /// Issue #52 — the engine's current user zoom fraction
        /// (`SetZoom`, clamped to `[0.25, 4.0]`; `1.0` before the first
        /// `RenderPage`). `SetZoom` / `SetDeviceScale` answer with this
        /// event, so every zoom control mirrors the ENGINE's value — one
        /// source of truth instead of one local signal per widget.
        /// Issue #239 — that's true once a `RenderPage` has run; a
        /// `SetZoom` / `SetDeviceScale` sent BEFORE the first one answers
        /// with `Event::ZoomPending` instead (there is no selection yet
        /// to build this event around).
        #[serde(default = "default_zoom")]
        zoom: f32,
        /// Issue #260 — the engine's document revision (the issue-#194
        /// `mutation_seq`, the same counter `Event::Painted.mutation_seq`
        /// carries) AFTER the command this event answers: bumped once per
        /// command that changed the document, never on a pure selection
        /// move. Together with `range` + `editing_story` it keys the
        /// shell's synchronous clipboard cache, replacing the hand-kept
        /// "which events invalidate" list. Additive — `0` from producers
        /// that predate it.
        #[serde(default)]
        document_revision: u64,
        /// Issue #423 — the family the caret run's LATIN slot (`w:ascii`,
        /// else `w:hAnsi`) resolves to after the full cascade: the run's
        /// own name → its theme binding (through `theme1.xml`) → the
        /// style chain → docDefaults → the layout's default face. A
        /// display name (`"Calibri"`), never the raw theme token
        /// (`minorHAnsi`). `attrs_at_caret.font_family` keeps reporting
        /// the run's own id (or the layout default) for older consumers.
        /// Additive — empty from producers that predate it.
        #[serde(default)]
        resolved_font_latin: String,
        /// Issue #423 — `resolved_font_latin`
        /// for the COMPLEX-SCRIPT slot (`w:cs` / `w:cstheme`, the theme's
        /// per-script entry for the caret's script): what Arabic / Hebrew
        /// text at the caret is shaped with.
        #[serde(default)]
        resolved_font_cs: String,
        /// Issue #423 — where each slot's resolved family came from, so a
        /// picker can mark a theme font ("Calibri (theme)").
        #[serde(default)]
        font_source: BridgeFontSources,
        /// Issue #420 — the caret run's resolved size / weight / slant /
        /// family id PER SCRIPT SLOT (Word's Font dialog: "Latin text" and
        /// "Complex scripts"). `attrs_at_caret` reports only the slot the
        /// caret's own text reads (`caret_font_slot`).
        #[serde(default)]
        slot_formats: BridgeSlotFormats,
        /// Issue #423 — the slot `attrs_at_caret` reports: `ComplexScript`
        /// when the caret's run is marked `<w:rtl/>` / `<w:cs/>` (Arabic
        /// typed here is), else `Latin`. Never `Both`.
        #[serde(default = "default_caret_font_slot")]
        caret_font_slot: FontSlot,
        /// Issue #345 — the editing restriction the document enforces
        /// (`<w:documentProtection w:enforcement="1">` with a restricting
        /// `w:edit`), so the shell can badge it; `None` for an
        /// unrestricted document. Additive: skipped on the wire when
        /// `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        protection: Option<ProtectionMode>,
        /// Issue #860 — the page colour and the watermark; absent when the
        /// pages have neither.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        page_marks: Option<BridgePageMarks>,
        /// Issue #1215 — the document divides words at the ends of its lines
        /// (`<w:autoHyphenation/>`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[tsify(optional)]
        auto_hyphenation: bool,
        /// Issue #387 — the command this event answers moved the caret
        /// by keyboard or programmatically (navigation, typing, an edit,
        /// undo / redo — `bridge::CommandMeta::reveals_caret`), so the
        /// shell scrolls `caret` into view. `false` for a pointer gesture
        /// (the user clicked where they are looking), Ctrl+A, a view
        /// change (zoom, device scale) or a property edit, and for every
        /// event produced outside `Engine::apply`. Additive — `false`
        /// from producers that predate it.
        #[serde(default)]
        reveal_caret: bool,
        /// Issue #616 — the pictures a rich paste (`PasteHtml`) carried
        /// that did not come across, counted per reason (one entry per
        /// reason, in [`PictureSkipReason`] order): over the clipboard's
        /// size budget, a format the paste does not take, only linked to a
        /// web address or a file the page cannot read (issue #614), or no
        /// picture data at all. The text arrives either way; non-empty
        /// means the shell must say what was left behind (`@nge/core`
        /// `lastPasteNotes()`). Empty on every other reply. Additive:
        /// skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        pictures_not_pasted: Vec<PictureNotPasted>,
        /// Issue #865 — the caret's paragraph stays out of its section's
        /// line numbering (its own `<w:suppressLineNumbers>`, else its
        /// style's). Additive.
        #[serde(default)]
        line_numbers_suppressed: bool,
        /// Issue #865 — the drop cap of the caret's paragraph
        /// (`DropCapKind::None`: it has none); absent where there can be
        /// none (a table, a header or note, a list item, a text that does
        /// not begin with a letter followed by more). Additive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        drop_cap: Option<BridgeDropCap>,
        /// Issue #801 — the character style (`<w:rStyle>`) of the text
        /// `attrs_at_caret` reports, the style armed for typing included;
        /// `None` when it is in none (the default one). Additive: skipped
        /// on the wire when `None`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        character_style_id: Option<String>,
        /// Issue #845 — what `ReplaceMatch` / `ReplaceAllMatches` did;
        /// `None` (skipped on the wire) on every other reply.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        replaced: Option<ReplaceReport>,
        /// Issue #846 — the link or cross-reference the collapsed caret
        /// touches (its text or either end), or the selected picture is in
        /// or has itself (issue #894). Additive: skipped on the wire when
        /// there is none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        link_at_caret: Option<LinkInfo>,
        /// Issue #788 — the words of the selected text, by the rule of
        /// [`EngineStats::word_count`] (Word's "3 of 104 words"). `None` for
        /// a collapsed caret, so typing costs no count.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        selection_words: Option<u32>,
        /// Issues #862 / #448 — the innermost content control (or legacy
        /// form field) the selection lies in, with what its frame and its
        /// popup need. Additive: skipped on the wire when there is none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        control: Option<ControlState>,
        /// Issue #47 — how the page shows tracked changes; absent for All
        /// Markup. Every position in this event addresses the stored
        /// document whatever the page shows.
        #[serde(default, skip_serializing_if = "MarkupView::is_default")]
        #[tsify(optional)]
        markup_view: MarkupView,
        /// The document has a tracked change; absent when it has none.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[tsify(optional)]
        has_changes: bool,
        /// Moves whenever the page shows another text: with the document,
        /// and with the view.
        #[serde(default)]
        #[tsify(optional)]
        page_revision: u64,
        /// Issue #1377 — moves when the definitions of the styles changed,
        /// by Undo and Redo too: a list of them is asked for again then.
        #[serde(default)]
        #[tsify(optional)]
        styles_revision: u64,
        /// Issue #898 — the equation the selection is in or covers alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        equation: Option<crate::EquationState>,
        /// Issue #850 — the page `caret` stands on, counted from 0 like the
        /// pages of [`Event::Painted`]; in a header or footer the page whose
        /// band is open. The status bar names it, wherever the view is.
        #[serde(default)]
        #[tsify(optional)]
        caret_page: u32,
    },
    /// Issue #239 — reply to `SetZoom` / `SetDeviceScale` when no
    /// `RenderPage` has run yet: there is no layout config to fold the
    /// value into, and no selection either (`render_page` always resets
    /// it), so answering with `SelectionChanged` would mean fabricating
    /// a selection over a document that doesn't exist yet. The engine
    /// stashes the value and composes it into the config the first
    /// `RenderPage` builds; this reply reports the (clamped) value
    /// directly instead of a misleading `Event::Error` for what is
    /// actually a successful, queued command.
    ZoomPending {
        /// The pending user-zoom fraction — the value just set by
        /// `SetZoom`, or the previously-queued one when this reply
        /// answers a `SetDeviceScale`.
        zoom: f32,
        /// The pending device scale, when one has been queued (by a
        /// `SetDeviceScale`, this one or an earlier one); `None` if only
        /// zoom has been set so far.
        #[serde(default)]
        #[tsify(optional)]
        device_scale: Option<f32>,
    },

    /* IME */
    CompositionUpdated {
        at: LogicalPos,
        text: String,
        target_range: Option<LogicalRange>,
        /// Issues #571 / #633 (clean-room cursor memo §10) — the selection
        /// this composition REPLACES, over paragraphs and cells alike: it
        /// starts at `at`, and the page no longer shows the selected text
        /// (review mode strikes it, as the commit will); the shell hides the
        /// highlight until the next `SelectionChanged`. The engine's
        /// selection itself is unchanged until the commit, so an empty or
        /// cancelled commit restores it. `None` for a composition at a
        /// collapsed caret.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        replaces: Option<LogicalRange>,
        /// Where the composed text begins on the page (device px, the
        /// `SelectionChanged.caret` contract): the windows of an input method
        /// open there. `None` once the selection moved away while composing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        caret: Option<Rect>,
        /// Issue #132 — the caret behind the composed text, where the shell
        /// draws it while composing. There whenever `caret` is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        caret_behind: Option<Rect>,
    },

    /* Editing feedback */
    FormattingChanged {
        range: LogicalRange,
        attrs: TextAttrs,
    },

    /* Accessibility */
    /// Fine-grained accessibility patches — broadcast after every document
    /// mutation (PHASE_4_HEADLESS_UI.md §10, Backlog #10). The first delta from
    /// any engine instance (boot or post-recovery) is a single `Replace`; every
    /// later delta carries only the paragraphs that actually changed.
    AccessibilityTreeDelta {
        patches: Vec<A11yPatch>,
    },

    /* Telemetry */
    Stats(EngineStats),

    /* Resource events */
    FontMissing {
        script: Script,
        requested: String,
    },
    /// Issue #472 - reply to `Command::SetFontPriority`: the EFFECTIVE
    /// per-script default faces now in force (loaded ids, covering the
    /// script, in declared order); a script whose declared list resolved to
    /// nothing is absent.
    FontPriorityApplied {
        priorities: Vec<FontPriority>,
    },

    /* Errors */
    /// Fatal — the worker is about to die; the TS client should recover.
    Trap {
        stack: String,
    },

    // ===================================================================
    // Phase 4 schema — PHASE_4_HEADLESS_UI.md §7.
    // ===================================================================
    /// Reply to [`crate::Command::HitTest`] — the logical position under
    /// the hit-tested pixel.
    HitResult {
        pos: LogicalPos,
        /// Issue #1239 — for [`crate::Command::HitTestInPage`]: the caret a
        /// press there would place, in document-absolute device pixels like
        /// `SelectionChanged.caret`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caret: Option<Rect>,
    },

    /// Issue #44 — reply to [`crate::Command::GetImageRects`]. Every
    /// inline image's absolute device-px rectangle plus its resize
    /// address. Empty when the document holds no images.
    ImageRects {
        images: Vec<ImageRect>,
    },

    /// Issue #853 — reply to [`crate::Command::GetPictureDetails`]; no
    /// details when no picture stands at that address (any more).
    PictureDetails {
        #[tsify(optional)]
        details: Option<PictureDetails>,
    },

    /// Issue #947 — reply to [`crate::Command::GetChart`]. No `data`: a chart
    /// whose numbers this editor does not change (points with x values of
    /// their own, a kind it does not draw). `locked`: only its looks can be
    /// changed, its numbers belong to cells it cannot write.
    ChartData {
        #[tsify(optional)]
        data: Option<ChartData>,
        locked: bool,
    },

    /// Issue #658 — reply to [`crate::Command::GetStyleGallery`]: the
    /// paragraph styles a style menu lists, in display order (quick styles
    /// first). `engine::DocumentTree::style_gallery` decides membership,
    /// order and names; the UI only renders the list.
    StyleGallery {
        paragraph_styles: Vec<StyleGalleryEntry>,
        /// Issue #801 — the character styles, by the same rules
        /// (`engine::DocumentTree::character_gallery`): the default one
        /// (`is_default`: applying it takes the text out of every other)
        /// first; the character half of a linked paragraph style is not
        /// listed apart (`StyleGalleryEntry::character_half`).
        #[serde(default)]
        character_styles: Vec<StyleGalleryEntry>,
        /// Issue #1298 — a part of one paragraph's text is selected: a style
        /// made from it is a character style, unless the user wants another.
        #[serde(default)]
        part_of_paragraph: bool,
    },

    /// Issue #866 — reply to [`crate::Command::GetCaptionContext`].
    CaptionContext {
        subject: CaptionSubject,
        /// The text there runs right to left: the Arabic labels fit.
        rtl: bool,
        /// The labels the document's captions use, in document order.
        labels: Vec<CaptionLabel>,
        /// Issue #1035 — the chapter such a caption is in, when the question
        /// named a heading level and the document has such a heading.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        chapter: Option<ChapterNumber>,
    },

    /// Issue #866 — reply to [`crate::Command::GetReferenceTargets`].
    ReferenceTargets {
        targets: Vec<ReferenceTarget>,
    },

    /// Issues #850 / #846 — reply to
    /// [`crate::Command::GetDocumentOutline`].
    DocumentOutline {
        /// Every heading of the body that has text, in document order.
        headings: Vec<OutlineHeading>,
        /// Every bookmark of the document: the body's in document order, then
        /// those of headers, footers, notes and text boxes.
        bookmarks: Vec<OutlineBookmark>,
    },

    /// Issue #845 — reply to [`crate::Command::GetFindSeed`].
    FindSeed {
        /// `None` when the selection is nothing to search for: collapsed,
        /// longer than a search, over several paragraphs, a picture.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        text: Option<String>,
    },

    /// Issue #846 — reply to [`crate::Command::GetLinkContext`].
    LinkContext {
        /// The link an edit would change; absent when it would make one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        link: Option<LinkInfo>,
        /// The text the link shows or would show (empty at a bare caret).
        /// Absent when it is not one line of text to edit: several
        /// paragraphs, a picture, a field.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        text: Option<String>,
        /// Issue #1035 — no link to edit, but the cross-reference the caret
        /// is in: it can be followed.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        reference: Option<LinkInfo>,
    },

    /// Issue #149 — reply to [`crate::Command::ResolveLinkAtPoint`]; no
    /// `link` when the point is on none (nor on a cross-reference, #1035).
    LinkTarget {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        link: Option<LinkInfo>,
        /// Issue #133 — the note whose reference is there.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        note: Option<NoteTip>,
    },

    /// Issue #845 — reply to [`crate::Command::Find`].
    FindResults {
        /// Every match in the document, whatever `rows` holds.
        count: u32,
        /// The place (0-based) of the match the live selection covers
        /// exactly; `None` when it covers none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        current: Option<u32>,
        /// The place of `rows[0]`.
        first_row: u32,
        rows: Vec<FindRow>,
        /// `SelectionChanged.document_revision` of the document searched.
        document_revision: u64,
    },

    /// Issue #845 — reply to [`crate::Command::GetFindHighlights`].
    FindHighlights {
        first_page: u32,
        last_page: u32,
        /// The asked pages that show a match, in page order.
        pages: Vec<FindPageHighlights>,
        document_revision: u64,
    },

    /// Issue #864 — reply to [`crate::Command::GetTableProperties`];
    /// `table` is absent when the selection is in no table.
    TableProperties {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        table: Option<crate::TablePropertiesReport>,
    },
    /// Issues #920 / #921 — reply to [`crate::Command::GetTextFields`];
    /// `fields` is absent when nothing is selected.
    TextFields {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        fields: Option<crate::TextFieldsReport>,
    },
    /// Issue #1214 — reply to [`crate::Command::GetParagraphProperties`].
    ParagraphProperties {
        /// What the selected paragraphs show.
        values: crate::ParagraphValues,
        /// What they would show without values of their own: their style's
        /// (the indents of a list item: its list's).
        style: crate::ParagraphValues,
    },
    /// Issue #1348 — reply to [`crate::Command::GetStyleProperties`].
    StyleProperties {
        style: StyleReport,
    },
    /// Issue #1221 — reply to [`crate::Command::GetNumbering`]: what the
    /// list menus show as chosen.
    Numbering {
        /// What stands in front of the item at the caret. Absent outside a
        /// list, and for a marker [`crate::Command::SetListFormat`] cannot
        /// make by itself (`1.1` holds the numbers of two levels).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        marker: Option<ListFormat>,
        /// The markers all levels of its list have, when they are one of the
        /// schemes.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        scheme: Option<ListScheme>,
        /// The bullets and number formats the document's lists have, in the
        /// order a reader meets them. A bounded number of them.
        #[serde(default)]
        used: Vec<crate::ListFormatInUse>,
        /// Issue #1222 — the number of the item at the caret. Absent for a
        /// bullet, and outside a list.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        number: Option<i32>,
        /// Issue #1224 — how the headings number themselves.
        #[serde(default)]
        headings: crate::HeadingNumbering,
    },
    /// Issue #864 — reply to [`crate::Command::GetTableStyleGallery`].
    TableStyleGallery {
        /// The accent the built-in tiles are drawn in.
        accent: u8,
        /// The current table's style in that accent, when it comes in
        /// accents: what "Table colour" applies.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        style_in_accent: Option<String>,
        /// The seven "Table colour" swatches (CSS): neutral, accents 1–6.
        swatches: Vec<String>,
        tiles: Vec<crate::TableStyleTile>,
    },

    /// Issue #938 — reply to [`crate::Command::GetThemeColors`]: the palette
    /// row by row, ten colours in each, the theme's own first and five rows
    /// of their shades. A document without a theme is offered Office's.
    ThemeColors {
        swatches: Vec<crate::ThemeSwatch>,
    },

    /// Reply to `Command::GetSelectionAsClipboard` — the selection as
    /// clipboard MIME payloads (`html` / `docx_fragment` populated since
    /// Phase 5 sprint 7's rich-clipboard work).
    ///
    /// Issue #579 — a picture travels by its BYTES: `html` writes each
    /// picture's `<img src="data:…">` (plus the document-local
    /// `data-rel-id` / `data-media-key` a same-document paste resolves),
    /// and `plain` leaves the picture out (no U+FFFC). A selection that is
    /// only pictures therefore has an empty `plain` and a non-empty `html`.
    ClipboardPayload {
        plain: String,
        html: String,
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        docx_fragment: Vec<u8>,
        /// Issue #579 — the picture blobs `html` embeds, once per media
        /// key in document order, for a clipboard flavour of their own
        /// (the shell writes a lone PNG as `image/png`). Bounded with the
        /// HTML's `data:` URIs by `engine::media::MAX_CLIPBOARD_MEDIA_BYTES`
        /// in all; a picture past it travels by key only. Additive: skipped
        /// on the wire when empty (every text-only copy keeps the pre-#579
        /// shape), and a pre-#579 payload decodes with none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        media: Vec<ClipboardMedia>,
        /// Issue #650 — the range this payload was copied from, as an
        /// explicit [`crate::Command::DeleteRange`] addresses it: the
        /// ordered selection, present only for a non-empty LINEAR
        /// selection in the BODY (`DeleteRange` is body-only and linear,
        /// so a story selection or a `TABLE_CELLS` rectangle has no
        /// explicit-range equivalent and leaves it `None`). The shell's
        /// asynchronous cut deletes exactly this range when the selection
        /// moved between the copy and the delete while the document did
        /// not change. Additive: skipped on the wire when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        /// Issue #914 — `html` with the hidden text the copy leaves out of
        /// every flavour (#857), present only when it leaves some out. It
        /// never goes on the clipboard: the shell keeps it, and a paste of
        /// this copy in the same page inserts it in the place of `html`, so
        /// a cut and pasted passage has its hidden text again. Additive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        own_html: Option<String>,
        /// Issue #1195 — what a CUT of this selection takes, where that is
        /// more than a copy: the mark of its last paragraph too, for a
        /// selection of whole paragraphs. Kept by the shell in the place of
        /// `own_html` when the selection is cut, so the paste brings back a
        /// paragraph, not only its letters. Additive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        cut_html: Option<String>,
    },

    /// Sprint 10 — broadcast a short, human-readable message describing
    /// a user-visible mutation ("Aligned center", "Page break inserted",
    /// "Comment added"). The TS shell pipes these into an `aria-live`
    /// region so screen readers narrate engine actions; the engine
    /// owns the wording + priority so the UI never has to compute
    /// ARIA semantics from event payloads.
    Announcement {
        priority: AnnouncementPriority,
        message: String,
        /// Issue #1322 — what the caret met ([`crate::Command::SetCaretReading`]):
        /// the pieces of `message`, the engine's words apart from the text of
        /// the document. The newest such message is the only one worth saying.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        spoken: Vec<SpokenPart>,
    },

    /// Issue #387 — the on-canvas highlight of every commented range, as
    /// per-line rectangles in absolute document device px (the
    /// `SelectionChanged.rects` space: pages stacked top to bottom with
    /// the paint's inter-page gap), computed from the BODY's laid-out
    /// lines exactly like selection rectangles (per visual run, so a
    /// BiDi line yields its discontinuous segments). Broadcast
    /// unsolicited on `subscribe()` (never a reply) after every command
    /// that changed the document or its painted geometry, only while
    /// the document has comments — plus one empty list when the last
    /// one goes, so the overlay clears. Additive: no `Command` carries
    /// it. A comment anchored past the laid-out band has no rects until
    /// layout reaches it.
    CommentHighlights {
        highlights: Vec<CommentHighlight>,
    },
    /// Issue #47 — the bars beside changed lines, in the views that have
    /// them. Broadcast like [`Event::CommentHighlights`]: unsolicited, after
    /// every command that changed the document, its view or its painted
    /// geometry, and one empty list when the last bar goes. Issue #1389 — of
    /// the pages that have a canvas, and again when one more gets its canvas.
    ChangeBars {
        bars: Vec<ChangeBar>,
    },

    /// Issue #390 - health of the worker's durable event log, broadcast
    /// unsolicited on `subscribe()` (like the accessibility deltas; never
    /// a reply, never produced by `Engine::apply`) whenever it changes.
    /// It replaces the ad-hoc untyped `CHECKPOINT` worker message: a
    /// failed engine-side `SNAPSHOT`, a failed snapshot write and a
    /// failed command-row append each count, are retried on a bounded
    /// 2/4/8 s clock, and flip `ok` to `false` once the retries are
    /// exhausted (the shell then tells the user their changes are not
    /// being protected). Additive: no `Command` carries it.
    CheckpointState {
        /// `true` while checkpoints (snapshots) and the command journal
        /// are landing; `false` once a failure's bounded retries ran out.
        ok: bool,
        /// Consecutive failed attempts in the current failure run
        /// (snapshot dispatch + snapshot write + journal append);
        /// `0` when healthy.
        failures: u32,
        /// The most recent failure's message, when one occurred.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        last_error: Option<String>,
        /// The command journal specifically is not being written: a
        /// recovery now would silently miss the commands in the gap.
        #[serde(default)]
        journal_failing: bool,
    },

    /// Issue #502 - the 2D-context health of the worker's page canvases,
    /// broadcast unsolicited on `subscribe()` (like `CheckpointState`;
    /// never a reply, never produced by `Engine::apply`) whenever a
    /// canvas loses or regains its context. A lost-and-restored 2D
    /// context comes back BLANK, and the engine's per-canvas display-list
    /// memo (#497) would skip repainting a page whose list did not
    /// change, so the worker forgets that canvas's memo and repaints it
    /// on `contextrestored`; this event is the visible half: a
    /// `contextrestored` that never arrives leaves `lost_pages`
    /// non-empty (Dev HUD row, telemetry `ERROR / CANVAS_CONTEXT_LOST`).
    /// Additive: no `Command` carries it.
    CanvasContext {
        /// Page indices (0 = the boot canvas) whose context is lost right
        /// now, ascending; empty when every canvas is healthy.
        #[serde(default)]
        lost_pages: Vec<u32>,
        /// Context losses this worker generation has seen.
        #[serde(default)]
        losses: u32,
        /// Context restorations this worker generation has seen (a
        /// restoration whose loss was never observed counts too).
        #[serde(default)]
        restores: u32,
    },

    /// Issues #861 / #763 - characters of the document that no loaded face
    /// draws as they are meant (they are painted as a visible box), broadcast
    /// unsolicited on `subscribe()` right BEFORE the reply of the command that
    /// laid them out; never a reply itself. The shell loads a face that has
    /// them and repaints. Each character is named once per document and per
    /// set of loaded faces. Additive: no `Command` carries it.
    MissingGlyphs {
        /// Meant as text: a text face is wanted, else any. (A picture, no box,
        /// while only a colour face has it.)
        text: String,
        /// Meant as colour emoji: a colour face is wanted.
        emoji: String,
        /// Issue #908 - the same, emoji by emoji: of each the characters one
        /// colour face must have to draw it (a family is one picture, or it
        /// falls apart into people). Additive: skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        emoji_clusters: Vec<String>,
        /// Issue #474 - the bold and italic text whose family has no such
        /// file loaded: it is painted thickened or slanted, in letters of
        /// another width. Additive: skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        styles: Vec<MissingStyle>,
        /// Issue #1196 - the font families the document names, as it spells
        /// them, that no loaded face is of: their text is drawn in another
        /// font. Additive: skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        families: Vec<String>,
        /// Issue #907 - those of them that letters of the document are set in
        /// and that are drawn in a font of other widths. Said when the document
        /// is read whole: opened, or another face is there. Additive: skipped
        /// on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        replaced: Vec<String>,
        /// Issue #474 - with new `families`: all the fonts of the document that
        /// others stand in for, as [`Event::DocumentLoaded`] has them. Additive:
        /// skipped on the wire when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        substituted: Vec<FontSubstitution>,
    },

    /// Issue #858 — the document holds a formula, on whatever page, and no
    /// loaded face is made for formulas (none has a `MATH` table), so it is
    /// set in the text faces: the shell loads its math face (`fonts.json`
    /// `math`) and has the page painted again. Broadcast unsolicited on
    /// `subscribe()` like [`Event::MissingGlyphs`]: right after it and ahead
    /// of the reply, so whoever awaits the command can wait for the face.
    MathFontWanted,

    /// Issue #445 — whether the open document's file has a password. The
    /// reply to `SetDocumentPassword`; broadcast ahead of the reply to every
    /// other command that changed it (another document, a recovery). It never
    /// holds the password.
    DocumentPassword {
        state: FilePasswordState,
    },

    /// Issue #1306 — the fonts the open document brings along. Broadcast ahead
    /// of the reply to the command that changed them (another document, a
    /// recovery).
    DocumentFonts {
        /// The families drawn with the document's own files, as it spells
        /// them.
        families: Vec<String>,
        /// Those with a file that is not used.
        refused: Vec<RefusedFont>,
    },
    /// Issue #1175 — reply to [`crate::Command::GetTableFrames`]: the tables
    /// on `page` of the text that is being edited. A table in a cell comes
    /// behind the one it stands in.
    TableFrames {
        page: u32,
        tables: Vec<crate::TableFrame>,
    },
}

/// Defines [`ErrorKind`], `ErrorKind::ALL` and `ErrorKind::name()` from ONE
/// variant list (issue #454, in the style of `command_meta!`): a variant
/// cannot exist without being listed in `ALL` and named, so the hand-kept
/// list the parity cross-check used to guard is gone. Attributes (docs) ride
/// on each variant; the declaration order is the wire order of `ALL`.
macro_rules! error_kinds {
    ( $( #[$enum_meta:meta] )* ; $( $( #[$meta:meta] )* $variant:ident ),+ $(,)? ) => {
        $( #[$enum_meta] )*
        pub enum ErrorKind {
            $( $( #[$meta] )* $variant ),+
        }

        impl ErrorKind {
            /// Every kind, in declaration order (issue #427). `tools/parity`
            /// joins it with the shell's `ERROR_TOAST_COPY`.
            pub const ALL: &'static [ErrorKind] = &[ $( ErrorKind::$variant ),+ ];

            /// The wire name (the variant name, as `Event::Error.kind` carries it).
            pub const fn name(self) -> &'static str {
                match self {
                    $( ErrorKind::$variant => stringify!($variant) ),+
                }
            }
        }
    };
}

/// Issue #866 — something a cross-reference can name.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct ReferenceTarget {
    pub kind: ReferenceKind,
    /// A caption's label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub label: Option<String>,
    /// The paragraph, or the place of the note's mark in it.
    pub at: crate::LogicalPos,
    /// Its number and text, for a list to choose from.
    pub text: String,
    /// The level of a heading or a list item, from 1.
    pub level: u8,
}

/// Issue #866 — the kind of a [`ReferenceTarget`].
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReferenceKind {
    NumberedItem,
    Heading,
    Footnote,
    Endnote,
    Caption,
}

/// Issue #866 — what a caption made now stands beside.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionSubject {
    Picture,
    Table,
    /// The caret's paragraph.
    Text,
}

/// Issue #866 — a label of [`Event::CaptionContext`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct CaptionLabel {
    pub label: String,
    /// The number a caption made above takes, spelled each way a
    /// [`crate::CaptionNumber`] can, in its order.
    pub above: Vec<String>,
    /// The number of one made below.
    pub below: Vec<String>,
}

/// Issue #1035 — the number of the chapter a caption is in; "0" where its
/// heading has none.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct ChapterNumber {
    /// Of a caption made above.
    pub above: String,
    /// Of one made below.
    pub below: String,
}

/// Issue #133 — what a pointer resting on a note's reference is shown.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct NoteTip {
    /// The note's text, a line per paragraph; a long one is cut.
    pub text: String,
    /// Issue #1340 — an endnote, else a footnote.
    #[serde(default)]
    pub endnote: bool,
    /// The reference, as `LinkInfo.rect`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub rect: Option<Rect>,
}

/// Issues #846 / #149 / #1035 — one link of the document, or a
/// cross-reference that can be followed like one.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct LinkInfo {
    /// Its paragraph, in the story the link is in.
    pub path: BlockPath,
    pub start: u32,
    pub end: u32,
    /// The full address as the document has it (a URL, or `#name`).
    /// Untrusted: show it as text, follow [`LinkInfo::destination`].
    pub address: String,
    pub destination: LinkDestination,
    /// The document's own tip for the link.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub tooltip: Option<String>,
    /// The part of the link on the line of the caret or the pointer, or the
    /// selected or floating picture that has it, in absolute document device
    /// px (as `SelectionChanged.rects`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub rect: Option<Rect>,
    /// Issue #1035 — a cross-reference: it is followed like a link, but its
    /// field decides what it says and where it leads, so no link command
    /// changes it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub reference: bool,
}

/// Issue #149 — what following a link does.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LinkDestination {
    /// Opens `url` (http, https, mailto, ftp or tel) outside the editor.
    Url { url: String },
    /// Goes to the bookmark `name` ([`crate::Command::GoToPlace`]); `title`
    /// is the text of its paragraph.
    Place {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        title: Option<String>,
    },
    /// A place this document does not have.
    Missing,
    /// An address an editor does not open: a script, a local file, a path
    /// relative to nowhere.
    Blocked,
}

/// Issue #658 — one row of [`Event::StyleGallery`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct StyleGalleryEntry {
    /// The `w:styleId` `Command::ApplyStyle` (a character style's:
    /// `Command::ApplyCharacterStyle`) takes.
    pub id: String,
    /// The name to show (`Heading 1` for Word's stored `heading 1`; any
    /// other `<w:name>` as written; the id for an unnamed style).
    pub name: String,
    /// In the Quick Styles section (`w:qFormat`); `false` = "More styles".
    pub quick: bool,
    /// A Word built-in the document does not define (`Heading 1` in a
    /// document without one); applying it sends its id like any other.
    pub latent: bool,
    /// The document's default paragraph style — what a paragraph naming no
    /// style (`SelectionChanged.paragraph_style_id` absent) is in; among the
    /// character styles, the default one of those.
    pub is_default: bool,
    /// Issue #1300 — one of the user's own, which `Command::DeleteStyle` takes;
    /// Word's own ones stay in every document.
    #[serde(default)]
    #[tsify(optional)]
    pub own: bool,
    /// Issue #801 — the character half of this paragraph style (`<w:link>`):
    /// text in it (`SelectionChanged.character_style_id`) is in this style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub character_half: Option<String>,
    /// Issue #844 — the built-in id by which a command names this paragraph
    /// style, whatever its own id is: `Heading1` for the `berschrift1` of a
    /// German document. Absent for a style that is no Word built-in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub builtin_id: Option<String>,
    /// The style's resolved text formatting for a preview (for a latent
    /// entry, the Word definition applying it materializes, #785).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub preview: Option<StylePreview>,
}

/// Issue #1348 — what a style says ([`Event::StyleProperties`]), what it has
/// from the styles it is based on and from the document included.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct StyleReport {
    pub id: String,
    /// The name a menu shows.
    pub name: String,
    /// Issue #1400 — one of the user's own, as in [`StyleGalleryEntry::own`]:
    /// it takes another name.
    pub own: bool,
    /// The look of its text; the font, the size, bold and italic of each
    /// script stand in `slot_formats`.
    pub attrs: TextAttrs,
    pub slot_formats: BridgeSlotFormats,
    /// The names of the two fonts, and where each comes from.
    pub font_latin: String,
    pub font_cs: String,
    pub font_source: BridgeFontSources,
    /// Issue #1375 — the language of its complex-script text; that of its Latin
    /// text is in `attrs`.
    pub language_cs: String,
    /// Its paragraphs; absent for a character style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub paragraph: Option<crate::ParagraphValues>,
    /// Issue #1375 — the tab stops its paragraphs show; a character style has
    /// none.
    pub tab_stops: Vec<BridgeTabStop>,
    /// Issue #1375 — the lines around its paragraphs, by the side of the page;
    /// absent: there are none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub borders: Option<BridgeCellBorders>,
    /// Issue #1300 — the style it is based on; absent: on none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub based_on: Option<NamedStyle>,
    /// The style of the paragraph behind one of its own, itself as a rule;
    /// absent for a character style.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub next: Option<NamedStyle>,
    /// The ids of the styles based on it, in however many steps: it can be
    /// based on none of them.
    pub heirs: Vec<String>,
    /// Of a character style alone: what neither it nor a style it is based on
    /// says, so that its text has it from the paragraph (`slot_formats` says it
    /// of a font, a size, bold and italic, as `mixed`). `attrs` shows it in
    /// the document's body text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub silent: Option<StyleSilence>,
}

/// A style another one names ([`StyleReport`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct NamedStyle {
    pub id: String,
    /// The name a menu shows.
    pub name: String,
}

/// See [`StyleReport::silent`]; `true`: nothing is said of it.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StyleSilence {
    pub color: bool,
    pub hidden: bool,
    pub spacing: bool,
    pub scale: bool,
    pub position: bool,
    /// Issue #1375 — the line under the text, the line through it, both kinds
    /// of capitals, superscript and subscript, the colour behind it.
    pub underline: bool,
    pub strike: bool,
    pub caps: bool,
    pub small_caps: bool,
    pub script: bool,
    pub behind: bool,
    /// Issues #1208 / #912.
    pub double_strike: bool,
    pub underline_color: bool,
    pub emphasis: bool,
    pub kerning: bool,
    pub ligatures: bool,
    /// The language of its Latin and of its complex-script text.
    pub language: bool,
    pub language_cs: bool,
}

/// Issue #658 — what a style menu row previews: the style's text
/// formatting through docDefaults → its `basedOn` chain → the default
/// character style.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct StylePreview {
    /// Font size in points; absent when no level of the cascade sets one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub font_size_pt: Option<f32>,
    pub bold: bool,
    pub italic: bool,
    /// Any visible underline.
    #[serde(default)]
    pub underline: bool,
    #[serde(default)]
    pub strike: bool,
    #[serde(default)]
    pub caps: bool,
    #[serde(default)]
    pub small_caps: bool,
    /// The explicit text colour; absent for automatic (and theme-only)
    /// colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub color: Option<Color>,
}

/// Issues #850 / #846 — one heading ([`Event::DocumentOutline`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct OutlineHeading {
    /// The heading paragraph: `SetSelection` to `{ path, offset: 0 }` goes
    /// to it. More than one step = a heading inside a table cell (Word's
    /// navigation pane leaves those out, its link dialog lists them).
    pub path: BlockPath,
    /// 1-based outline level (`Heading 1` = 1), at most 9.
    pub level: u8,
    /// The heading's text on one line, never empty.
    pub text: String,
    /// The number a numbered heading shows (`2.1`), without its text.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub number: Option<String>,
}

/// Issue #846 — one bookmark ([`Event::DocumentOutline`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct OutlineBookmark {
    pub name: String,
    /// Where the bookmark starts, in its story.
    pub at: LogicalPos,
    /// Word's own (`_Toc…`, `_Ref…`, `_GoBack`): a list shows it only when
    /// asked.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// The header, footer, note or text box it is in; absent for the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub area: Option<crate::HeaderFooterArea>,
}

/// Issue #845 — one row of the results list ([`Event::FindResults`]): the
/// match with the text around it, on one line.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct FindRow {
    pub before: String,
    /// The match as the document spells it.
    pub found: String,
    pub after: String,
    /// The direction of its paragraph.
    pub direction: Direction,
    /// The kind of story it is in; `None` for the body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub area: Option<crate::HeaderFooterArea>,
    /// `false`: found, but the caret cannot be put there (a text box inside
    /// a note, or in a table inside a table). `GoToMatch` steps over it.
    pub reachable: bool,
}

/// Issue #845 — the matches one page shows ([`Event::FindHighlights`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct FindPageHighlights {
    /// 0-based page.
    pub page: u32,
    /// One rect per line and direction run a match covers, in device px from
    /// the PAGE's top left corner.
    pub rects: Vec<Rect>,
    /// Issue #1040 — those of the current match, which are not in `rects`
    /// then, where the selection does not show which one it is: it covers a
    /// whole field, the match only some of the field's text.
    #[serde(default)]
    pub current: Vec<Rect>,
}

/// Issue #845 — what a replacement did
/// ([`Event::SelectionChanged::replaced`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReplaceReport {
    /// Matches that got the new text. `0` from `ReplaceMatch` when the
    /// selection was no match.
    pub replaced: u32,
    /// Matches left alone because the document is protected there, or a
    /// content control is locked or takes no typing (issue #862).
    pub skipped: u32,
}

/// Issue #387 — one top-level comment's on-canvas highlight
/// ([`Event::CommentHighlights`]). Replies ride their thread root's range
/// and are not listed separately.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct CommentHighlight {
    /// The comment's `w:id` (the comments rail's `CommentSnapshot.id`).
    pub id: u32,
    /// Display author for the hover label (empty when the comment has
    /// none).
    pub author: String,
    /// `<w15:commentEx w15:done="1">` — the overlay tints a resolved
    /// thread more faintly.
    pub resolved: bool,
    /// Per-line rectangles, document order. A collapsed (point) comment
    /// yields one narrow marker at its anchor; an anchor the laid-out
    /// lines do not reach yields none.
    pub rects: Vec<Rect>,
    /// Issue #465 — the paragraph it begins in reads from the right: the
    /// first rect begins at its right edge.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub rtl: bool,
}

error_kinds! {
/// Issue #348 — the class of an [`Event::Error`] the shell can present
/// specifically.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
;
    /// The document package exceeded the reader's resource limits (a part
    /// or the whole package inflating past its byte budget, too many ZIP
    /// entries, XML nested too deep or holding too many elements): the
    /// open was refused before anything was allocated from the package's
    /// own size claims. The previous document stays open.
    PackageTooLarge,
    /// Issue #364 - a tracked (review-mode) deletion the engine refuses:
    /// nothing changed. The shell shows a visible, non-modal refusal
    /// instead of letting the key press appear to do nothing. Since issue
    /// #365 a range across table cells or over a table is RECORDED (rows
    /// marked deleted, `<w:trPr><w:del/>`), so only a range whose end
    /// addresses no paragraph is refused.
    TrackedDeletionRefused,
    /// Issue #345 — the file is an encrypted (password-protected) Office
    /// document: an OLE compound file (`D0 CF 11 E0 A1 B1 1A E1`) carrying
    /// an MS-OFFCRYPTO / ECMA-376 Part 2 `EncryptedPackage`, not a ZIP. The
    /// open was refused; the previous document stays open. Issue #445 — a
    /// save answers it while the file's password is not known
    /// ([`crate::FilePasswordState::Forgotten`]).
    EncryptedDocument,
    /// Issue #345 — the document's enforced `w:documentProtection` refused
    /// the command (a read-only document, comments-only, tracked-changes
    /// only, or an edit outside form-field content). Nothing changed.
    Protected,
    /// Issue #345 — `OpenDocument.password` does not open the encrypted
    /// package. The previous document stays open.
    WrongPassword,
    /* Issue #427 - the remaining refusals, typed. Closed and additive: a
    new refusal either reuses one of these or adds a variant AND its
    `ERROR_TOAST_COPY` entry (`tools/parity` fails on a kind with neither
    copy nor a declared own presentation). */
    /// The command needs a selection / caret and the engine has none.
    NoSelection,
    /// The position does not address a paragraph (a stale or out-of-range
    /// address).
    NotInParagraph,
    /// The command is body-only (or text-box-only) and a note, text box,
    /// header or footer is being edited.
    InStory,
    /// The command is not supported inside a table cell (text boxes,
    /// section breaks).
    InTableCell,
    /// `SetFieldInstruction` found no field at the caret.
    NoFieldAtCaret,
    /// Issue #898 — the equation holds something the editor does not read, and
    /// a change would lose it. Nothing changed.
    EquationReadOnly,
    /// The command's target (a comment, style, picture, field, table, text
    /// box chain) does not exist (any more).
    NoSuchTarget,
    /// `SetHeaderFooterLink` while no header or footer is being edited.
    NotInHeaderFooter,
    /// A well-formed command the engine does not support at this place or
    /// for this input (PDF as an open format, a TOC outside the body, ...).
    UnsupportedHere,
    /// A numeric argument is outside its allowed range (table dimensions,
    /// text-box extent, picture EMU (#459), font size (#501), render date).
    /// A `NaN` / infinite one is
    /// [`ErrorKind::InvalidArgument`] (issue #407).
    OutOfRange,
    /// A required text argument is empty (a field code, a glyph string).
    EmptyInput,
    /// Text boxes nest deeper than the layout allows.
    NestingTooDeep,
    /// The engine is not ready for the command yet (no layout config, a
    /// font not loaded).
    NotReady,
    /// The command is accepted by the schema but not implemented.
    Unimplemented,
    /// An internal failure (paint, rasterize, serialize, export); nothing
    /// the user can fix by changing their input.
    Internal,
    /// The file is not a readable document (a corrupt package that is not
    /// one of the typed open refusals above).
    InvalidDocument,
    /// Issue #407 — a numeric argument of the command was `NaN` or
    /// infinite (`Command::first_non_finite`; the message names the
    /// field). Nothing was applied. A host / shell bug rather than a user
    /// mistake, but like every #427 refusal it is shown (toast copy), never
    /// silent.
    InvalidArgument,
    /// Issue #491 — the package opened as a ZIP but is damaged: a part is
    /// not well-formed XML beyond a faithful repair (two root elements, an
    /// end tag that closes nothing, markup cut off — `DocxError::
    /// MalformedXml`, #483), a required part is missing, or the archive is
    /// not a readable ZIP. The message names the part and the offset (never
    /// document bytes); the open was refused and the previous document stays
    /// open. A legacy / unknown format (`.doc`) stays
    /// [`ErrorKind::InvalidDocument`].
    DocumentUnreadable,
    /// Issue #862 — the edit reaches into a content control whose content
    /// is locked (`w:lock` `contentLocked` / `sdtContentLocked`).
    ControlContentLocked,
    /// Issue #862 — the edit would delete a content control that must stay
    /// (`sdtLocked` / `sdtContentLocked`).
    ControlLocked,
    /// Issue #862 — typing into a content control that takes none: a
    /// drop-down list, a check box, a picture.
    ControlNotTypable,
    /// Issue #448 — a text form field already holds as many characters as
    /// its `<w:maxLength>` allows.
    FormFieldFull,
    /// Issue #897 — with the pictures put in the document would get larger
    /// than this editor opens again.
    PicturesTooLarge,
    /// Issue #865 — review mode is on and the engine cannot record this
    /// change as a tracked one yet (a drop cap, a page number's line in a
    /// header or footer). Nothing was changed: an edit the reviewer cannot
    /// see is worse than none.
    CannotTrackChange,
    /// Issue #47 — the page shows the Original
    /// ([`crate::MarkupView::Original`]), where an edit would not show.
    /// Nothing was changed.
    OriginalView,
    /// Issue #1298 — a style of the document, or one of Word's own, has the
    /// name asked for (two names that differ in case only are one).
    StyleNameTaken,
    /// Issue #1298 — a style cannot have the name: it is empty, longer than
    /// 253 characters, or holds a comma, a semicolon, a backslash or a brace.
    StyleNameInvalid,
}

/// Issue #345 — an enforced editing restriction (`w:documentProtection`
/// `w:edit`, spelled as in OOXML on the wire).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "camelCase")]
pub enum ProtectionMode {
    /// No edits at all.
    ReadOnly,
    /// Comments only.
    Comments,
    /// Every edit is tracked; review mode is forced on.
    TrackedChanges,
    /// Only form-field content (content controls, text form fields).
    Forms,
}

impl ProtectionMode {
    /// Every mode, in declaration order.
    pub const ALL: &'static [ProtectionMode] = &[
        ProtectionMode::ReadOnly,
        ProtectionMode::Comments,
        ProtectionMode::TrackedChanges,
        ProtectionMode::Forms,
    ];

    /// The serde wire spelling (`w:edit`), e.g. `"trackedChanges"`.
    pub const fn wire_name(self) -> &'static str {
        match self {
            ProtectionMode::ReadOnly => "readOnly",
            ProtectionMode::Comments => "comments",
            ProtectionMode::TrackedChanges => "trackedChanges",
            ProtectionMode::Forms => "forms",
        }
    }
}

/// Issue #406 — one coalesced reader diagnostic on
/// [`Event::DocumentLoaded::warnings`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct ReadWarning {
    /// The stable class (also the telemetry code, see
    /// [`crate::ReadWarningCount`]).
    pub kind: ReadWarningKind,
    /// The archive entry the warning concerns (`word/styles.xml`,
    /// `_rels/.rels`), when the reader knows it; `None` for diagnostics
    /// raised deep inside a part walk (measures, fields).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub part: Option<String>,
    /// The specifics, for the details list and the Dev HUD: the attribute
    /// and its raw value (`w:pgMar/@w:top = "99999" → 31680 twips`), the
    /// limit that was hit, the relationship target. Never document text;
    /// never sent to telemetry (which carries `kind` counts only).
    pub detail: String,
    /// How many identical warnings (same kind, part and detail) this entry
    /// stands for; at least 1.
    #[serde(default = "one_warning")]
    pub count: u32,
}

/// `serde(default)` for [`ReadWarning::count`].
fn one_warning() -> u32 {
    1
}

/// Issue #406 — the class of a [`ReadWarning`]: one variant per
/// `format_docx::DocxWarning` class, PascalCase on the wire like
/// [`ErrorKind`]. The spelling is a stable telemetry code — never rename a
/// variant, only add.
#[derive(
    Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
pub enum ReadWarningKind {
    /// Issue #111 — a table nested past the reader's depth cap was kept as
    /// an opaque block (its bytes survive a save; its inner structure is
    /// not editable).
    TableNestingTooDeep,
    /// Issue #349 / #407 — a measure attribute held an unusable value (not
    /// a number, `NaN`, infinite, a unit its type does not allow, negative
    /// where only non-negative values are legal); the default applies.
    InvalidMeasure,
    /// Issue #349 / #407 — a measure attribute (twips, or a DrawingML /
    /// VML EMU coordinate) held a finite value outside its range; it is
    /// used clamped.
    MeasureClamped,
    /// Issue #350 — complex fields still open in their instruction part
    /// when their paragraph ended were closed there.
    UnclosedField,
    /// Issue #350 — a field `separate` / `end` with no open field was
    /// ignored.
    StrayFieldChar,
    /// Issue #350 — complex fields nested past the reader's cap; the extra
    /// levels stay hidden code.
    FieldNestingTooDeep,
    /// Issues #325 / #394 — a WordprocessingML part binds the namespace
    /// under a non-canonical prefix; it was normalised and read, and is
    /// regenerate-only on save (its bytes are no longer reused verbatim).
    NonCanonicalNamespaces,
    /// Issue #325 — the main part is not WordprocessingML; it reads as an
    /// empty document.
    NotWordprocessingMl,
    /// Issue #353 — the package's `officeDocument` relationship names a
    /// part the archive lacks; the conventional `word/document.xml` was
    /// used.
    MainPartFallback,
    /// Issue #353 — a relationship target escapes the package and was
    /// ignored.
    UnsafeRelationshipTarget,
    /// Issues #439 / #434 / #435 — a WordprocessingML part is not
    /// well-formed XML (bytes that are not UTF-8, a raw `&`, an excluded
    /// character, an undeclared namespace prefix, a truncated part, …).
    /// Repaired up front where a faithful repair exists — the part is then
    /// regenerate-only on save — else read as it is (the detail says
    /// which).
    MalformedPart,
    /// Issue #567 — the document was imported from the legacy Word
    /// 97-2003 binary format (`.doc`, `format-doc`) and a class of its
    /// content is not in it (drawn shapes, tables nested deeper than the
    /// model nests) or was too damaged to read whole (its lists, notes,
    /// style sheet, …); the detail names the class, the count how many. A
    /// save writes a `.docx`.
    LegacyContentNotImported,
    /// Issue #805 — a `.html` file has pictures the document does not: one
    /// entry per reason (the detail), the count how many.
    PictureNotLoaded,
    /// Issue #1197 — nothing went wrong: the file is digitally signed. The
    /// signature stays until a change is saved; it was not checked.
    DigitallySigned,
    /// Issue #1193 — nothing went wrong: the file has macros. They stay in
    /// it and are never run here.
    MacrosNotRun,
    /// Issue #496 — a damaged file was opened as far as it can be read
    /// ([`crate::PackageLimitsOverride::repair`]), and part of this is missing
    /// or not what it was (the detail names the parts of the file): the text.
    DamagedText,
    /// Issue #496 — likewise: headers, footers or notes.
    DamagedStory,
    /// Issue #496 — likewise: pictures; a grey one stands in for a lost one.
    DamagedPicture,
    /// Issue #496 — likewise: styles, lists, settings or the theme.
    DamagedLook,
    /// Issue #496 — likewise: anything else in the file.
    DamagedPart,
    /// Issues #1406 / #1408 — nothing is wrong with the file, but a drawing or
    /// a chart (the detail) has more in it than is drawn of one: the page shows
    /// only a part of it. The file keeps all of it.
    CutShort,
}

/// Issue #579 - one picture blob a [`Event::ClipboardPayload`] carries:
/// the source document's media key, the picture's MIME type and its
/// encoded bytes (the same bytes its `<img src="data:…">` holds).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct ClipboardMedia {
    pub key: String,
    pub content_type: String,
    #[serde(with = "serde_bytes")]
    #[tsify(type = "Uint8Array")]
    pub data: Vec<u8>,
}

/// Issue #616 - why a picture of a paste did not come across
/// ([`PictureNotPasted`]). A stable code: never rename a variant, only add.
#[derive(
    Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PictureSkipReason {
    /// Over the clipboard's picture budget (16 MiB): the copying editor
    /// carried it by key only, or the picture itself is larger.
    TooLarge,
    /// A format the paste does not take (only PNG, JPEG, GIF and WebP):
    /// EMF / WMF / TIFF / BMP / SVG, or picture data that does not decode.
    UnsupportedFormat,
    /// Issue #614 - only a web address (`http:` / `https:`): the editor
    /// does not download pictures (it is cross-origin isolated, and a paste
    /// must not reach out to the network on the user's behalf).
    WebAddress,
    /// Issue #614 - only a link to a file the page cannot read: Word's
    /// `file:///…/clip_image001.png`, an e-mail's `cid:` attachment, a
    /// `blob:` URL of another page, a relative path.
    LinkedFile,
    /// No picture data at all.
    NoData,
    /// Issue #968 - a drawing (a shape, a chart, SmartArt) that only the
    /// document it was copied in can show; its text is pasted.
    Drawing,
    /// Issue #1084 - a text box pasted into a text box or a note, which hold
    /// none (as in Word); its text is pasted.
    TextBox,
    /// Issue #1120 - a picture pasted into a content control that holds text
    /// alone.
    TextOnly,
    /// Issue #1125 - with it the document would hold more pictures than one
    /// that can be opened again.
    NoRoom,
}

/// Issue #616 - `count` pictures of one paste that did not come across for
/// one `reason` ([`Event::SelectionChanged::pictures_not_pasted`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct PictureNotPasted {
    pub reason: PictureSkipReason,
    pub count: u32,
}

/// Issue #485 - one coalesced write decision on
/// [`Event::DocumentSaved::notes`]: the bridge mirror of
/// `format_docx::WriteNote`, one entry per kind (the engine sums the
/// repeats). Tagged like every bridge enum: `{ type:
/// "FORBIDDEN_CHARACTERS_REPLACED", count: 3 }`. The spelling is a stable
/// code (the telemetry [`SaveNoteKind`] mirrors the variants) - never
/// rename a variant, only add.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SaveNote {
    /// Issue #467 - `count` characters XML 1.0 cannot carry (a C0 control
    /// other than TAB / LF / CR, `U+FFFE`, `U+FFFF`) reached the writer
    /// and were written as U+FFFD instead.
    ForbiddenCharactersReplaced { count: u32 },
    /// A regenerated paragraph's source markup was stale: `markers`
    /// must-survive markers (legacy form fields, content-control
    /// boundaries) were written at positions clamped to the current text.
    StaleMarkupClamped { markers: u32 },
    /// Issue #245 - `count` run-level content controls would have crossed
    /// a regenerated wrapper (hyperlink, revision, field) or another
    /// control after an edit and were widened to enclose it so the part
    /// stays well-formed.
    InlineWrapperWidened { count: u32 },
    /// Issue #1193 - the file asked for may not hold macros, so the
    /// document's are not in it.
    MacrosLeftOut,
    /// Issue #1197 - the document's digital signature does not hold for what
    /// was changed, so it is not in the file.
    SignatureRemoved,
    /// Issue #1190 - `count` content controls were changed whose connection
    /// to the document's data the editor cannot follow: each is a control of
    /// its own now, or Word would put the old value back.
    BindingsRemoved { count: u32 },
}

/// Issue #485 - the class of a [`SaveNote`], the telemetry code
/// (`TelemetryKind::DocSave`): PascalCase on the wire like
/// [`ReadWarningKind`]. Never rename a variant, only add.
#[derive(
    Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
pub enum SaveNoteKind {
    ForbiddenCharactersReplaced,
    StaleMarkupClamped,
    InlineWrapperWidened,
    MacrosLeftOut,
    SignatureRemoved,
    BindingsRemoved,
}

impl SaveNote {
    /// This note's class.
    pub const fn kind(&self) -> SaveNoteKind {
        match self {
            SaveNote::ForbiddenCharactersReplaced { .. } => {
                SaveNoteKind::ForbiddenCharactersReplaced
            }
            SaveNote::StaleMarkupClamped { .. } => SaveNoteKind::StaleMarkupClamped,
            SaveNote::InlineWrapperWidened { .. } => SaveNoteKind::InlineWrapperWidened,
            SaveNote::MacrosLeftOut => SaveNoteKind::MacrosLeftOut,
            SaveNote::SignatureRemoved => SaveNoteKind::SignatureRemoved,
            SaveNote::BindingsRemoved { .. } => SaveNoteKind::BindingsRemoved,
        }
    }

    /// How many occurrences the note stands for.
    pub const fn count(&self) -> u32 {
        match self {
            SaveNote::ForbiddenCharactersReplaced { count }
            | SaveNote::InlineWrapperWidened { count }
            | SaveNote::BindingsRemoved { count } => *count,
            SaveNote::StaleMarkupClamped { markers } => *markers,
            SaveNote::MacrosLeftOut | SaveNote::SignatureRemoved => 1,
        }
    }
}

/// Issue #190 - what one [`ExportNote`] is about: the bridge mirror of
/// `format_pdf::PdfWarning` (a picture's `ImageSkipReason` is a kind of its
/// own: each asks something else of the user). A stable code, PascalCase on
/// the wire like [`SaveNoteKind`]; the telemetry `DOC_EXPORT` sample counts
/// by it. Never rename a variant, only add.
#[derive(
    Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord,
)]
pub enum ExportNoteKind {
    /// A picture whose data the document does not hold.
    PictureDataMissing,
    /// A picture in a format a PDF cannot carry and the exporter does not
    /// convert (EMF, WMF, SVG, unrecognised bytes):
    /// [`ExportNote::formats`] names them.
    PictureFormatUnsupported,
    /// A picture in a known format, stored in a way this kind of PDF cannot
    /// carry: a lossless / arithmetic / 12-bit JPEG, a 16-bit BMP, a palette
    /// TIFF.
    PictureEncodingUnsupported,
    /// A picture whose data is truncated or corrupt.
    PictureDamaged,
    /// A picture with more pixels than one picture of a PDF may have.
    PictureTooLarge,
    /// A picture past what all pictures of one export may take together
    /// (issue #710).
    PictureBudgetSpent,
    /// Characters set in a font the export could not embed (issue #681).
    TextFontMissing,
    /// Characters no loaded font draws (issue #681).
    TextNotDrawable,
    /// Glyphs without a usable position or size (issue #681).
    TextNotPlaceable,
    /// Text in a font that may not or cannot be put into a file (issues
    /// #1307 / #632), written in another one: [`ExportNote::fonts`].
    FontNotEmbeddable,
    /// See-through fills or lines of drawings (issue #856), written opaque
    /// because this kind of PDF allows no transparency (PDF/A-1b, PDF/X-3):
    /// what lies under them does not show.
    TransparencyFlattened,
    /// PDF/UA: a picture without alternative text in the document - the
    /// file says only "Image" there (issue #711).
    PictureWithoutAltText,
    /// The tagged file is written without object streams (issue #711): it
    /// shows everything and is only larger. Telemetry-grade: `@nge/core`
    /// words no notice for it.
    WrittenUnpacked,
}

/// Issue #190 - one coalesced thing a PDF export (or a print, which is a PDF
/// export) left out of the file: [`Event::PdfExported::notes`], one entry
/// per kind, the engine sums the repeats.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct ExportNote {
    pub kind: ExportNoteKind,
    /// How many pictures (a picture the document shows in several places
    /// counts once) or characters it stands for.
    pub count: u32,
    /// The names of the formats a [`ExportNoteKind::PictureFormatUnsupported`]
    /// entry covers (`"EMF"`, `"SVG"`, ...), each once, in the order the
    /// document shows them; an unrecognised one is not named. Skipped when
    /// empty (every other kind).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub formats: Vec<String>,
    /// The characters a [`ExportNoteKind::TextNotDrawable`] entry stands for
    /// (issue #1025), each once: the first few, then `\u{2026}`. Text of the
    /// document: never sent anywhere. Skipped when empty (every other kind).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub characters: Vec<String>,
    /// The families of an [`ExportNoteKind::FontNotEmbeddable`] entry. Never
    /// sent anywhere. Skipped when empty (every other kind).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub fonts: Vec<String>,
}

impl Event {
    /// An [`Event::Error`] carrying its [`ErrorKind`] (issue #427).
    pub fn error_kind(kind: ErrorKind, message: impl Into<String>) -> Self {
        Event::Error {
            message: message.into(),
            kind: Some(kind),
            command: None,
        }
    }

    /// A plain [`Event::Error`] (no [`ErrorKind`]).
    pub fn error(message: impl Into<String>) -> Self {
        Event::Error {
            message: message.into(),
            kind: None,
            command: None,
        }
    }

    /// Issue #469 — stamp the answered command's wire name on an
    /// [`Event::Error`] that does not carry one yet; every other event
    /// (and an already-attributed error) passes through unchanged.
    pub fn with_command(mut self, wire_name: impl FnOnce() -> String) -> Self {
        if let Event::Error { command, .. } = &mut self
            && command.is_none()
        {
            *command = Some(wire_name());
        }
        self
    }
}

/// Sprint 10 — `aria-live` priority for an `Event::Announcement`. The
/// TS shell routes `Polite` into an `aria-live="polite"` region (the
/// reader waits for the user to stop typing) and `Assertive` into an
/// `aria-live="assertive"` region (the reader interrupts immediately).
///
/// Engine-side mapping: every user-visible mutation emits `Polite`;
/// only error / blocked-action notifications emit `Assertive`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnnouncementPriority {
    Polite,
    Assertive,
}

/// Issue #1322 — a piece of what is said about the place of the caret.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SpokenPart {
    /// Words of the engine, in English: the shell says them in the language
    /// of the interface.
    Words { text: String },
    /// Text of the document, said as it stands and in its own language.
    Text {
        text: String,
        /// Issue #1362 — as [`A11yRun::languages`].
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        languages: Vec<String>,
        /// Issue #1362 — the text of the part in front goes on, in another
        /// language: nothing is said between the two.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[tsify(optional)]
        goes_on: bool,
    },
}

/// Sprint 10 — lightweight wire shape for the page geometry of the
/// section under the caret. Units are layout pt (1/72 in) at scale=1,
/// matching `engine::PageGeometry` exactly; the UI converts to its
/// preferred unit (in / mm / pt) for display.
///
/// "Lightweight" matters: `SelectionChanged` fires on every keystroke
/// and pointer move. Eight `f32`s + one `u32` + one enum is a single
/// 40-ish byte struct, allocation-free across the wasm bridge.
/// Sprint 15 (#13) — wire shape for the paragraph-under-caret's
/// `<w:pPr><w:ind>` indentation, in layout pt (1/72 in) at scale=1.
/// Drives the Ruler's indent-handle read-back + clobber-free commits.
///
/// `first_line_pt` is **signed** to match `Command::SetParagraphIndent`'s
/// convention: a positive value is a first-line indent (`<w:firstLine>`),
/// a negative value is a hanging indent (`<w:hanging>`). The engine stores
/// the two as mutually-exclusive non-negative twip fields and folds them
/// into this single signed pt here so the UI round-trips a drag without
/// re-deriving the sign.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
pub struct BridgeIndent {
    /// Leading-edge indent (`<w:start>` / `<w:left>`).
    pub start_pt: f32,
    /// Trailing-edge indent (`<w:end>` / `<w:right>`).
    pub end_pt: f32,
    /// Signed first-line offset: `> 0` → `<w:firstLine>`, `< 0` → `<w:hanging>`.
    pub first_line_pt: f32,
}

/// Issue #815 — the space before / after of the selected paragraphs, in
/// points: each one's own (its style, its table's style and automatic gaps
/// resolved; what a neighbour makes of it is not counted). `None`: the
/// selection holds paragraphs that differ.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
pub struct BridgeParagraphSpacing {
    pub before_pt: Option<f32>,
    pub after_pt: Option<f32>,
    /// Issue #863 — the line spacing, as a multiple of single: also `None`
    /// for an exact or a least height.
    #[serde(default)]
    pub line: Option<f32>,
    /// Issue #863 — the leading and the trailing indent.
    #[serde(default)]
    pub start_pt: Option<f32>,
    #[serde(default)]
    pub end_pt: Option<f32>,
    /// Issue #1200 — the side of the page all of them stand at: `Left`,
    /// `Right`, `Center` or one of the justified ones, never `Start` / `End`.
    #[serde(default)]
    pub align: Option<Alignment>,
    /// Issue #1200 — the indents from the left and the right margin.
    #[serde(default)]
    pub left_pt: Option<f32>,
    #[serde(default)]
    pub right_pt: Option<f32>,
}

/// Issue #70 — which band SLOT a story edits, mirroring the page role
/// that was double-clicked (`engine::HeaderFooterRole` wire twin).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum BridgeHfRole {
    #[default]
    Default,
    First,
    Even,
}

/// Phase 3 (#39) — wire shape for the active header/footer story riding
/// `Event::SelectionChanged.editing_story`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct BridgeStoryRef {
    /// Which band is being edited.
    pub area: HeaderFooterArea,
    /// Relationship id of the story's part — the key into the engine's
    /// header/footer maps. Diagnostic + dedup value for the shell (two
    /// pages showing the same part share a rid).
    pub rid: String,
    /// The ANCHOR page (0-based): where the user entered the story and
    /// where the caret/selection geometry is projected. Edits reflect on
    /// every page of the owning section at the next paint.
    pub page: u32,
    /// Issue #70 — which slot (Default / First / Even) the anchor
    /// page's role selected; names the story in the UI chip.
    pub role: BridgeHfRole,
    /// Issue #70 — `true` when the edited part is INHERITED from an
    /// earlier section (Word's "Same as Previous"); `false` when the
    /// story's section owns the slot. Drives the Link-to-Previous
    /// toggle state.
    pub linked: bool,
    /// Issue #70 — 0-based index of the story's owning section; the
    /// UI disables Link-to-Previous at index 0 (nothing precedes it).
    pub section_index: u32,
    /// Issue #162 — the header or footer the edited TEXT BOX stands in; the
    /// fields above are then that part's slot. Absent for a box of the body
    /// and for every other story.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub band: Option<HeaderFooterArea>,
}

/// Issue #77 — wire shape for the field under the selection
/// (`Event::SelectionChanged.field_at_caret`).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct BridgeFieldRef {
    /// Verbatim field code (`PAGE \* MERGEFORMAT`).
    pub instruction: String,
    /// Upper-cased leading keyword (`PAGE`, `DATE`, `TOC`, …).
    pub keyword: String,
    /// Start of the field's cached-result range — a SOURCE position,
    /// the same space as `SelectionChanged.range` (unchanged by the
    /// code view). `SetSelection { range: start..end }` selects the
    /// field; `SetFieldInstruction { at: end }` addresses it.
    pub start: LogicalPos,
    /// End of that range (one past the last result byte).
    pub end: LogicalPos,
    /// `true` when the selection covers the field exactly.
    pub selected: bool,
}

#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct BridgeSectionGeometry {
    pub width_pt: f32,
    pub height_pt: f32,
    pub margin_top_pt: f32,
    pub margin_right_pt: f32,
    pub margin_bottom_pt: f32,
    pub margin_left_pt: f32,
    pub orientation: PageOrientation,
    /// Issue #610 — the section's TEXT area on an odd page: its left edge
    /// from the page's and its width, pt. The margins above are what the
    /// document says (what page setup edits); a binding gutter
    /// (`<w:pgMar w:gutter>`) takes its room on top of one of them, so
    /// `width_pt - margin_left_pt - margin_right_pt` is not the text width
    /// of a bound document. Additive.
    #[serde(default)]
    pub text_left_pt: f32,
    #[serde(default)]
    pub text_width_pt: f32,
    /// `<w:cols w:num>` — 1 for the default single-column body.
    pub columns: u32,
    /// `<w:cols w:space>` — inter-column gutter in pt.
    pub column_gutter_pt: f32,
    /// Issue #705 — the section's columns as they are laid out, in reading
    /// order: what the Columns dialog lists. One entry (the text width) for
    /// a single column. Additive.
    #[serde(default)]
    pub cols: Vec<BridgeColumn>,
    /// Issue #705 — `<w:cols w:equalWidth>`: Word's "Equal column width".
    #[serde(default)]
    pub equal_column_width: bool,
    /// Issue #705 — `<w:cols w:sep>`: Word's "Line between".
    #[serde(default)]
    pub column_separator: bool,
    /// Issue #705 — `<w:sectPr><w:bidi/>`: Word's "Section direction".
    pub direction: Direction,
    /// Phase 3 (#40) — 0-based index of the caret's section in document
    /// order. Drives the StatusBar "Sec i/n" indicator + QA assertions.
    pub section_index: u32,
    /// Phase 3 (#40) — total section count in the document.
    pub section_count: u32,
    /// Issue #74 — the covering section's `<w:titlePg/>` state; drives
    /// the "Different first page" checkbox.
    pub title_pg: bool,
    /// Issue #74 — the DOCUMENT-wide `<w:evenAndOddHeaders/>` state
    /// (settings.xml; rides section geometry for checkbox convenience).
    pub even_odd_headers: bool,
    /// Issue #865 — the page borders a `SetPageBorders` here starts from:
    /// the section's, or the ones `page_border_pages` says the document has
    /// (the caret may be past the only page that shows them). A side with a
    /// line is present, its style `None` when it is none of the four the
    /// command sets (an artwork border). Absent when no side has one.
    /// Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub page_borders: Option<BridgeCellBorders>,
    /// Issue #865 — which pages of the DOCUMENT have them (Word's "Apply
    /// to").
    #[serde(default)]
    pub page_border_pages: PageBorderPages,
    /// Issue #865 — the section's line numbers; absent when its lines are
    /// not numbered. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub line_numbering: Option<BridgeLineNumbering>,
    /// Issue #1050 — how the section's pages are counted (`<w:pgNumType>`):
    /// the format, a `w:fmt` value, and the number its first page starts at;
    /// absent when the count goes on from the section in front. Additive.
    #[serde(default)]
    pub page_number_format: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub page_number_start: Option<u32>,
    /// Issue #1339 — how the section's notes are numbered; absent when as Word
    /// does it by itself (footnotes 1, 2, 3, endnotes i, ii, iii, through the
    /// whole document). Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub footnote_numbering: Option<NoteNumbering>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub endnote_numbering: Option<NoteNumbering>,
    /// Issue #1194 — the number of the chapter stands in front of the page's
    /// ("2-14"); absent when it does not. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub page_number_chapter: Option<crate::CaptionChapter>,
    /// Issue #610 — the DOCUMENT-wide `<w:mirrorMargins/>` state:
    /// `margin_left_pt` / `margin_right_pt` are the inside / outside
    /// margins, and an even page has them the other way round. Additive.
    #[serde(default)]
    pub mirror_margins: bool,
    /// Issue #1080 — `<w:sectPr><w:vAlign>`. Additive.
    #[serde(default)]
    pub vertical_alignment: PageVerticalAlignment,
    /// Issue #998 — how many sections a page setup command changes that
    /// names no place: the ones the selection touches, 1 for a caret. When
    /// the caret's own is not among them (the selection ends right where it
    /// starts) everything above but `section_index` is of the last one that
    /// is. Additive.
    #[serde(default)]
    pub selected_sections: u32,
    /// Issue #998 — what these sections do not agree on: a control that
    /// shows it has no one value to show. Absent when they agree. Additive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub mixed: Vec<SectionPart>,
    /// Issue #1142 — the text area the caret stands in: what the ruler shows.
    /// It is measured on the caret's own page, one with mirrored margins too
    /// (issue #611), where the margins above are those of an odd page.
    #[serde(default)]
    #[tsify(optional)]
    pub caret_area: Option<BridgeTextArea>,
}

/// A text area on its page: a column, the inside of a table cell, of a note or
/// of a text box.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
pub struct BridgeTextArea {
    /// From the left edge of the paper.
    pub left_pt: f32,
    pub width_pt: f32,
}

/// A part of a section's page setup the selected sections can differ in
/// ([`BridgeSectionGeometry::mixed`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionPart {
    PaperSize,
    Orientation,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    Direction,
    Columns,
    LineNumbering,
    PageBorders,
    VerticalAlignment,
}

/// Issue #865 — a section's line numbers (Word's dialog "Line Numbers").
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
pub struct BridgeLineNumbering {
    pub restart: LineNumberRestart,
    pub count_by: u32,
    /// The first number a count shows.
    pub start_at: u32,
    /// Points between the numbers and the text; absent = automatic.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub distance_pt: Option<f32>,
}

/// Sprint 10 — wire shape for the active cell's shading + per-edge
/// borders. Mirror of `engine::CellProperties`'s
/// CellPropertiesDialog-relevant subset; `grid_span`, `v_merge`,
/// `cell_margins` are deliberately omitted (the dialog does not edit
/// them).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default)]
pub struct BridgeCellProperties {
    pub shading: Option<Color>,
    /// The edges the cell shows (issue #864): its own, else what its table
    /// and table style draw there.
    pub borders: BridgeCellBorders,
    /// Issue #79 — `<w:bidiVisual>` of the table the caret is in (the
    /// table `Command::SetTableProperties` / the table context menu
    /// address): `true` ⇒ right-to-left visual column order. Issue #175 —
    /// the INNERMOST table, like [`Self::address`].
    #[serde(default)]
    pub table_bidi_visual: bool,
    /// Issues #484 / #175 — the active cell in table-command coordinates:
    /// what a table command for "this cell" must carry. Always present
    /// when the engine reports cell properties (optional on the wire only
    /// so an older producer still decodes). Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub address: Option<TableCellAddress>,
}

/// Issues #484 / #175 — where a table cell sits, in the coordinates every
/// table command takes: the table's own path (the INNERMOST table holding
/// the cell, at any depth) and the cell's region on that table's logical
/// GRID — never the per-row cell index a `PathStep::Cell` counts. A merged
/// cell is one region: `col` is its first grid column and `col_span` its
/// `gridSpan`; `row` is the first row of its `vMerge` run and `row_span`
/// the run's length.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
pub struct TableCellAddress {
    pub table_path: BlockPath,
    pub row: u32,
    /// First GRID column of the cell.
    pub col: u32,
    pub row_span: u32,
    pub col_span: u32,
}

/// Per-flag "this attribute is mixed across the selection" bitmap that
/// rides on `Event::SelectionChanged`. The toolbar reads it to switch
/// each button between OFF / ON / INDETERMINATE — without it, a
/// selection that crosses a bold/non-bold boundary would mis-render
/// the start position's bold state as the whole selection's.
///
/// Each field is `true` iff the characters in the selection don't
/// unanimously agree on that attribute — read through the text-style
/// cascade, as the toolbar reads a caret. A collapsed caret reports all
/// `false` (there's no range to disagree over).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default)]
pub struct AttrsMixed {
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    /// Issue #773 — the selection holds more than one font size (each
    /// character's size in the script slot it is laid out with): the
    /// size box shows blank, and entering any size applies it.
    #[serde(default)]
    pub font_size: bool,
    /// Issue #773 — the selection holds more than one font family (the
    /// family each character resolves to): the family box shows blank.
    #[serde(default)]
    pub font_family: bool,
    /// Issue #857 — part of the selection is hidden text: the Font
    /// dialog's "Hidden" box is neither on nor off.
    #[serde(default)]
    #[tsify(optional)]
    pub hidden: Option<bool>,
    /// Issue #308 — `true`: part of the selection is superscript, another
    /// part is not. So are the three below.
    #[serde(default)]
    #[tsify(optional)]
    pub superscript: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub subscript: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub caps: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub small_caps: Option<bool>,
    /// Issue #1154 — the selection holds text in more than one language of
    /// one script: the language list shows blank.
    #[serde(default)]
    #[tsify(optional)]
    pub language: Option<bool>,
    /// Issue #1344 — the selection holds text of more than one character
    /// scale: the Font dialog's box is empty. So are the two below, for the
    /// spacing and the position.
    #[serde(default)]
    #[tsify(optional)]
    pub scale: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub spacing: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub position: Option<bool>,
    /// Issue #1208 — part of the selection has a double line through it; the
    /// lines under it have more than one colour.
    #[serde(default)]
    #[tsify(optional)]
    pub double_strike: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub underline_color: Option<bool>,
    /// Issue #912 — more than one emphasis mark, size kerning begins at, set
    /// of ligatures.
    #[serde(default)]
    #[tsify(optional)]
    pub emphasis: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub kerning: Option<bool>,
    #[serde(default)]
    #[tsify(optional)]
    pub ligatures: Option<bool>,
}

/// Issue #423 — where a script slot's resolved family came from (the
/// cascade level that named it).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FontSource {
    /// The run's own formatting names the family: its direct
    /// `<w:rFonts>` name, a toolbar / Font-dialog pick, an armed pending
    /// (sticky) style.
    Explicit,
    /// A theme binding (`w:asciiTheme` / `w:hAnsiTheme` / `w:cstheme`, at
    /// any cascade level) resolved through the document theme, including
    /// its per-script entries (`<a:font script="Arab">`).
    Theme,
    /// The style cascade names it: the character / paragraph style chain
    /// or docDefaults (`<w:rPrDefault>`).
    Style,
    /// Nothing in the document names the slot; the family is the layout's
    /// default face for the script (the font stack's fallback).
    #[default]
    Default,
    /// Issue #329 — the document names a family the engine does not have
    /// (at any cascade level, theme included), and the substitution table
    /// supplied the face the slot's text is shaped with (Carlito for
    /// Calibri, Noto Naskh Arabic for Simplified Arabic). The resolved
    /// name stays the document's ("Calibri").
    Substituted,
}

/// Issue #329 — one font substitution layout makes for the open document
/// (`text_pipeline::SUBSTITUTIONS`): a family the document names in one
/// script slot, and the loaded face that stands in for it.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct FontSubstitution {
    /// The family the document names, as the substitution table spells
    /// it (`"Calibri"`, `"Simplified Arabic"`).
    pub family: String,
    /// The script slot whose text the substitute shapes: `Latin` or
    /// `ComplexScript` (never `Both`).
    pub slot: FontSlot,
    /// The substitute's family name (`"Carlito"`).
    pub substitute: String,
    /// The substitute's loaded font id (`"carlito"`).
    pub substitute_id: String,
    /// `true` when the substitute is metric-compatible with `family`
    /// (same advance widths, so line breaks follow the original); `false`
    /// for a closest-style pick (every Arabic row).
    pub metric_compatible: bool,
}

/// Issue #1307 — which face of which family a font file is
/// ([`Event::FontLoaded`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct LoadedFace {
    /// The name a document says for it, as fonts are listed.
    pub family: String,
    pub bold: bool,
    pub italic: bool,
}

/// Issue #1306 — a font that is not used ([`Event::DocumentFonts`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct RefusedFont {
    pub family: String,
    pub reason: FontRefusal,
}

#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
pub enum FontRefusal {
    /// Its maker does not let it travel in a document (`OS/2` `fsType`).
    Restricted,
    /// The file is damaged, missing or too large.
    Unreadable,
}

/// Issue #474 — a weight and slant the document asks of a family and no loaded
/// face of it has ([`Event::MissingGlyphs`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct MissingStyle {
    /// The loaded id of the family's regular face (`"liberation-serif"`).
    pub font_id: String,
    pub bold: bool,
    pub italic: bool,
}

/// Issue #423 — [`FontSource`] per script slot.
///
/// Issue #474 — `*_from_theme` records the theme origin independently of
/// `latin` / `complex_script`: a family the engine substitutes reads
/// `Substituted` whatever cascade level named it, which used to hide that
/// the document's theme did ("Calibri" through `+Body` shows "(Carlito)",
/// not "(theme → Carlito)"). It is `true` whenever the slot's family was
/// named by a theme binding — so it is redundant with `Theme` and is the
/// only carrier of the origin when the source reads `Substituted`.
/// Additive: skipped on the wire when `false`, absent decodes as `false`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
pub struct BridgeFontSources {
    pub latin: FontSource,
    pub complex_script: FontSource,
    #[serde(default, skip_serializing_if = "is_false")]
    #[tsify(optional)]
    pub latin_from_theme: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    #[tsify(optional)]
    pub complex_script_from_theme: bool,
    /// Issue #474 — the family that draws a slot that reads `Substituted`
    /// (`"Carlito"`). Additive: skipped on the wire otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub latin_stand_in: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub complex_script_stand_in: Option<String>,
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// Issue #420 — one script slot of the formatting at the caret, fully
/// resolved (cascade + theme + pending style), as the Font dialog seeds
/// its "Latin text" / "Complex scripts" sections. Fonts are keyed by the
/// toolbar / font-registry id (`TextAttrs.font_family`'s spelling);
/// the display name is `SelectionChanged.resolved_font_*`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct BridgeSlotFormat {
    /// Resolution id of the slot's family (`"amiri"`, `"calibri"`, …).
    pub font_family: String,
    /// Points.
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    /// Issue #430 — what the selected text does not agree on in this slot;
    /// absent when it agrees on everything, and for a caret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub mixed: Option<BridgeSlotMixed>,
}

/// Issue #430 — the values of one script slot that differ within the
/// selection. Unlike [`AttrsMixed`], which reads each run in the set its text
/// SHOWS, this reads the slot of every run: it is what a write to the slot
/// (the Font dialog's section for it) replaces.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BridgeSlotMixed {
    pub font_family: bool,
    pub font_size: bool,
    pub bold: bool,
    pub italic: bool,
}

/// Issue #420 — [`BridgeSlotFormat`] per script slot.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
pub struct BridgeSlotFormats {
    /// `<w:sz>`, `<w:b>`, `<w:i>`, `w:ascii` / `w:hAnsi`.
    pub latin: BridgeSlotFormat,
    /// `<w:szCs>`, `<w:bCs>`, `<w:iCs>`, `w:cs`.
    pub complex_script: BridgeSlotFormat,
}

/// Font vertical metrics, scaled to a requested pixel size.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default)]
pub struct FontMetrics {
    pub units_per_em: u16,
    pub ascent: f32,
    pub descent: f32,
    pub leading: f32,
    pub cap_height: f32,
    pub x_height: f32,
}

/// Engine-side capabilities reported in `Event::Ready`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct EngineCapabilities {
    pub simd: bool,
    pub shared_array_buffer: bool,
    pub max_document_pages: u32,
    pub formats: Vec<DocFormat>,
}

/// Memory + performance counters, re-emitted on `Command::RequestStats`.
/// Issue #87 — why a paint was laid out degraded. Mirrors
/// `layout::DegradeReason` one-to-one (the engine maps at the bridge
/// boundary; the layout crate has no serde), plus the engine-level notes
/// the paginator cannot raise (`NavExpansionStalled`, issue #499).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LayoutDegradeReason {
    /// A single line (or an atomic table) taller than the page budget was
    /// placed on a fresh page and clips past the bottom margin.
    OversizeLine,
    /// A keep-with-next chain could not move with its follower; the
    /// constraint was released (watchdog stage a).
    KeepChainDropped,
    /// Issue #180 — a `<w:keepLines>` paragraph could not move whole;
    /// the constraint was released and it split where it stood (watchdog
    /// stage a). Distinct from `KeepChainDropped` (a keep-*next* chain).
    KeepLinesDropped,
    /// Issue #180 — a widow/orphan-controlled paragraph's split could not
    /// be adjusted to avoid a single line on either side; the constraint
    /// was released (watchdog stage a). Distinct from `KeepChainDropped`
    /// / `KeepLinesDropped`.
    WidowControlDropped,
    /// Repeated table header rows left no room for a body row on a
    /// continuation page; the repeat was suppressed there (stage a).
    HeaderRepeatDropped,
    /// A footnote band left no body budget on a fresh page; the block was
    /// placed over the band instead of being bounced forever.
    FootnoteOverflow,
    /// Watchdog stage (b): a churning block was pinned at the cursor.
    FrozenPlacement,
    /// Watchdog stage (c): the page cap was hit; the remaining flow was
    /// appended without further page breaks.
    PageCap,
    /// An incremental (viewport-culled) band failed its prefix invariant
    /// against the previous band; the engine demoted to a full reflow.
    FastPathMismatch,
    /// A paragraph layout-cache entry failed its post-conditions and was
    /// re-laid from scratch.
    CacheMismatch,
    /// The table autofit shrink solver hit its iteration cap; column
    /// floors were used as-is.
    AutofitCap,
    /// Issue #82 — the anchor of a floating object the text-wrap loop held
    /// in place left the page; its cutouts were dropped and it paints over
    /// the text where it landed.
    WrapObjectFrozen,
    /// Issue #82 — the anchor → position → wrap → reflow loop oscillated: an
    /// object was held where it had been highest, with the text around it
    /// there; or the loop hit its pass cap and the current pages were accepted.
    WrapOscillation,
    /// Issue #82 — a tight / through object had no usable wrap polygon;
    /// its bounding box was used (square wrap).
    WrapPolygonFallback,
    /// Issue #81 — the TOC page-number post-pass hit its re-run cap
    /// without a fixed point; the last observed numbers were stamped.
    PageRefCap,
    /// Issue #129 — the per-page footnote renumbering pass
    /// (`<w:numRestart w:val="eachPage"/>`) hit its one re-run without a
    /// fixed point (the restarted labels' widths kept moving references
    /// across pages); the last pass's labels were kept.
    NoteRestartCap,
    /// Issue #141 — an in-front body float reached into the page's
    /// footnote band and was too tall to lift clear of it; it was pinned
    /// at the body top and paints over the band.
    FloatClampedByNotes,
    /// Issue #318 — a table nested past the layout's nesting cap was
    /// flattened to its paragraphs (stacked, in document order, in the
    /// cell holding it) instead of laid out as a grid.
    NestingCapped,
    /// Issue #379 — a TABLE layout-cache entry (the nested-table memo or
    /// the content-keyed table cache that survives between paints) failed
    /// its post-conditions and the table was re-laid from scratch.
    /// Distinct from `CacheMismatch` (the paragraph cache).
    TableCacheMismatch,
    /// Issue #347 — the paragraph float-wrap composer hit its defensive
    /// band cap: the rest of the paragraph was composed ignoring its
    /// float cutouts (painted, nothing dropped). Unreachable for any
    /// finite plan, so a note means the termination argument broke.
    FloatWrapCapped,
    /// Issue #499 — a navigation-driven band expansion (`MoveCaret`,
    /// `PageDown`, a hit-test past the band) raised the cull target and
    /// the band did not grow: the cull's running height (an oversize line
    /// can push the paginator's cursor far past its page) stays above any
    /// deeper target. The engine fell back to one full layout instead of
    /// raising the target forever.
    NavExpansionStalled,
    /// Issue #669 — the continuous-section column balance found no
    /// arrangement whose columns all end on the page (a block taller than
    /// the page's room, already clipped by the flow); the flow's own
    /// unbalanced placement was kept.
    ColumnBalanceFallback,
    /// Issue #1020 — the dashed, wavy and striped borders of a page need
    /// more pieces than a page may have (a crafted table with thousands of
    /// rows); the rest of them were drawn as solid lines.
    BorderPatternCapped,
    /// Issue #1159 — a justified line asks for more Kashida strokes than a
    /// line may hold (Arabic text at a character scale of a few percent); the
    /// room they were to fill stays white.
    KashidaCapped,
}

/// Issue #602 — a place in the body's part of page `page` that belongs to its
/// header or footer. `rect` is page-local, in device px.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq)]
pub struct BandDrawing {
    pub page: u32,
    pub area: HeaderFooterArea,
    pub rect: Rect,
}

/// Issue #87 — one degradation note on `Event::Painted`. `page` is the
/// 0-based page being filled when the paginator applied it; `None` for
/// document-level or sub-paginator notes (cache / autofit / fast path).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct LayoutDegraded {
    pub reason: LayoutDegradeReason,
    pub page: Option<u32>,
}

#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
pub struct EngineStats {
    pub wasm_heap_bytes: u32,
    pub document_tree_bytes: u32,
    pub glyph_cache_entries: u32,
    pub undo_stack_depth: u32,
    pub fonts_resident: u32,
    pub last_paint_ms: f32,
    pub last_command_ms: f32,
    /// Sprint 8 (UI Edition) — total paragraph count across the
    /// active document, including paragraphs nested in tables.
    pub paragraph_count: u32,
    /// Words of the body, its tables, footnotes and endnotes, as Word for
    /// the web counts them (issue #788, `engine::text_count`): no headers,
    /// footers, text boxes or tracked deletions.
    pub word_count: u32,
    /// Characters (Unicode scalars, spaces included) of the same text.
    pub character_count: u32,
    /// Issue #500 (item 3) — estimated bytes held by the paragraph layout
    /// cache (`engine-wasm/src/paragraph_cache.rs`, #457; its budget is
    /// 192 MiB). Additive: `0` from a producer that predates the field.
    #[serde(default)]
    pub paragraph_cache_bytes: u64,
    /// Issue #500 — paragraph boxes currently cached.
    #[serde(default)]
    pub paragraph_cache_entries: u64,
    /// Issue #500 — paragraph-cache lookups answered from the cache since
    /// the engine was created (a recovery's fresh engine starts at 0).
    #[serde(default)]
    pub paragraph_cache_hits: u64,
    /// Issue #500 — paragraph-cache lookups that laid the paragraph out.
    #[serde(default)]
    pub paragraph_cache_misses: u64,
    /// Issue #500 — estimated bytes held by the content-keyed table box
    /// cache (#379; 32 MiB budget).
    #[serde(default)]
    pub table_cache_bytes: u64,
    /// Issue #500 — table boxes currently cached.
    #[serde(default)]
    pub table_cache_entries: u64,
    /// Issue #500 — table-box lookups served by a verified cached box since
    /// the engine was created.
    #[serde(default)]
    pub table_cache_hits: u64,
    /// Issue #500 — table-box lookups that laid the table out (absent or
    /// stale).
    #[serde(default)]
    pub table_cache_misses: u64,
}

/// A full accessibility snapshot of the document — the structure mirrored into
/// the screen-reader DOM (PHASE_4_HEADLESS_UI.md §10). Carried by the
/// `A11yPatch::Replace` reset patch.
///
/// Phase 5 PR 3b: widened from a flat `paragraphs` list to a node list so a
/// table can appear inline with paragraphs. Cells nest further `nodes` —
/// recursive in shape; PR 3b only emits paragraphs inside cells.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yTree {
    pub nodes: Vec<A11yNode>,
}

/// A top-level (or nested) accessibility node — a paragraph, a table,
/// (issue #73) a header/footer story container, (issue #165) a text
/// box story region, or (issue #203) a footnote / endnote story region.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum A11yNode {
    Paragraph(A11yParagraph),
    Table(A11yTable),
    Story(A11yStory),
    TextBox(A11yTextBox),
    Note(A11yNote),
    /// Issue #1323 — a comment thread, behind the paragraph its text begins in.
    Comment(A11yComment),
}

/// Issue #1323 — a comment with its answers, a region (`role="comment"`) of its
/// own; the runs it is on name it by `id` ([`A11yRun::comments`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yComment {
    /// `"comment-<w:id>"`.
    pub id: String,
    /// Empty when the file does not say.
    pub author: String,
    /// One line per paragraph.
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub resolved: bool,
    /// In the order they were written.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub replies: Vec<A11yReply>,
}

/// Issue #1323 — an answer to a comment.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yReply {
    pub author: String,
    pub text: String,
}

/// Issue #1323 — the tracked change a run is part of.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yChange {
    pub kind: A11yChangeKind,
    /// Empty when the file does not say.
    pub author: String,
}

#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum A11yChangeKind {
    Inserted,
    Deleted,
    /// It stood somewhere else before.
    MovedHere,
    /// It stands somewhere else now.
    MovedAway,
}

/// Issue #203 — which note family an [`A11yNote`] region or an
/// [`A11yNoteRef`] reference mark belongs to.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum A11yNoteKind {
    #[default]
    Footnote,
    Endnote,
}

/// Issue #203 — one footnote / endnote story mirrored into the
/// screen-reader DOM. A FOOTNOTE (`role="doc-footnote"`) sits right after
/// the paragraph holding its first reference (after that paragraph's
/// text-box regions), in the same node list — top level for a body
/// paragraph, the cell's `nodes` for a cell paragraph. ENDNOTES are
/// appended at the very end of the top-level list, in first-reference
/// order; the mirror wraps that contiguous suffix in one
/// `role="doc-endnotes"` section. A note is its own node, so an edit
/// inside it patches only that region (`A11yPatch::Update`).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
pub struct A11yNote {
    /// Footnote or endnote. (Not `kind`: that is the node's tag.)
    pub note_kind: A11yNoteKind,
    /// Stable region id — `"footnote-<w:id>"` / `"endnote-<w:id>"`. The
    /// reference marks' [`A11yNoteRef::id`] names it; the shell derives
    /// the DOM `id` from it and matches it against the active note story
    /// (`editing_story` area `Footnote` / `Endnote`, `rid` = the w:id).
    pub id: String,
    /// The note's `w:id` (what `editing_story.rid` carries).
    pub note_id: u32,
    /// Display marker in document order (`"1"`, `"iv"`, …); empty for a
    /// custom-marked reference (the author's own mark follows in text).
    /// Issue #129 — a footnote of an `eachPage` section carries its
    /// per-page label as painted by the current layout.
    pub marker: String,
    pub nodes: Vec<A11yNode>,
}

/// Issue #203 — the note a reference-mark run points at: the mirror
/// renders the run as `role="doc-noteref"` linking to the region whose
/// [`A11yNote::id`] equals `id`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
pub struct A11yNoteRef {
    pub kind: A11yNoteKind,
    pub id: String,
}

/// Issue #215 — which inline object family an [`A11yObjectRef`] names.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum A11yObjectKind {
    Image,
    TextBox,
    /// Issue #858 — a formula: `alt` is what it reads as in one line
    /// (`x=(-b±√(b^2-4ac))/2a`), `id` is empty.
    Math,
    /// Issue #860 — a horizontal line, mirrored as a `role="separator"`
    /// (no `id`, no `alt`).
    HorizontalLine,
    /// Issue #871 — a manual page break, a `role="separator"` that says what
    /// it is (no `id`, no `alt`).
    PageBreak,
    /// Issue #871 — a manual column break, likewise.
    ColumnBreak,
}

/// Issue #215 — the inline image / text box a run's `U+FFFC` placeholder
/// stood for: the mirror renders an [`A11yObjectKind::Image`] run as
/// `<img role="img" alt="…">` (from `alt`), and an
/// [`A11yObjectKind::TextBox`] run as a reference to the
/// [`A11yTextBox`] region whose `id` equals this one's `id`. `text` on
/// the carrying [`A11yRun`] is empty — the object IS the run's content,
/// not a marker like a note reference's display number.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yObjectRef {
    pub kind: A11yObjectKind,
    /// [`A11yObjectKind::Image`] — the engine's `DocumentTree::media` key
    /// (issue #188) the picture paints from. [`A11yObjectKind::TextBox`]
    /// — the region's [`A11yTextBox::id`].
    pub id: String,
    /// The picture's `<wp:docPr descr>` / `name` (issue #44), or the text
    /// box's `<wp:docPr descr>` / `name` (issue #165); `None` when the
    /// source object carries neither.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub alt: Option<String>,
}

/// Issue #165 — one text box story mirrored into the screen-reader DOM as
/// a `role="group"` region, placed right AFTER the paragraph its anchor
/// lives in (in the same node list: top level for a body paragraph, the
/// cell's `nodes` for a cell paragraph, the parent box's `nodes` for a
/// box nested in a box). `nodes` use the exact body paragraph / table
/// shapes. A box is its own node, so an edit inside it patches only
/// that region (`A11yPatch::Update`), never the whole tree.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yTextBox {
    /// Stable address of the box — the same `host path @ anchor byte`
    /// string `BridgeStoryRef.rid` carries while the box's story is
    /// being edited (`"0@5"`, `"2.1x0.0@3"`); a nested box appends its
    /// story-relative address after a `/` (`"0@5/0@12"`). The shell
    /// matches it against `editing_story.rid` to mark the active region.
    pub id: String,
    /// `<wp:docPr name>` — the region's accessible name, when present.
    pub name: Option<String>,
    /// `<wp:docPr descr>` (alt text) — the region's accessible
    /// description, when present.
    pub description: Option<String>,
    pub nodes: Vec<A11yNode>,
}

/// Issue #73 — one REFERENCED header/footer part mirrored into the
/// screen-reader DOM (`role="banner"`-analog for headers,
/// `role="contentinfo"` for footers). Band text was invisible to
/// assistive tech before this. Ordered after the body nodes: headers
/// rid-sorted, then footers.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yStory {
    /// `true` = header part, `false` = footer part.
    pub header: bool,
    /// Relationship id — stable across edits of the same part.
    pub rid: String,
    pub nodes: Vec<A11yNode>,
}

/// One paragraph in the accessibility tree — a `<p>` in the mirror DOM.
///
/// Carries no id: the engine has no stable paragraph identity, so `diff_a11y`
/// matches paragraphs by content and the patches address them by position.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yParagraph {
    /// The DOCUMENT base direction (the layout config's), identical on
    /// every paragraph. Kept for existing consumers; the mirror's per-`<p>`
    /// `dir` reads [`Self::resolved_direction`].
    pub direction: Direction,
    /// Issue #195 — THIS paragraph's resolved base direction, by the same
    /// precedence layout uses: explicit paragraph direction (`<w:bidi>`),
    /// then UAX #9 first-strong auto-direction, then the document base.
    /// Region paragraphs (text box, header / footer) resolve on their own
    /// and inherit nothing from their anchor. Additive.
    pub resolved_direction: Direction,
    /// Issue #628 — the paragraph is a document heading of this level
    /// (1–9): its own `<w:outlineLvl>`, else its style's outline level or
    /// built-in `heading N` name — what a table of contents and the PDF
    /// outline collect. The mirror renders `role="heading"` +
    /// `aria-level`. Absent, and off the wire, on body text. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub heading: Option<u8>,
    /// Issue #758 — the paragraph is a list item that shows a marker.
    /// Absent, and off the wire, on every other paragraph. A numbered
    /// heading carries both this and [`Self::heading`]; the mirror reads
    /// it as a heading whose text starts with the number. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub list: Option<A11yListItem>,
    pub runs: Vec<A11yRun>,
}

/// Issue #758 — the list facts of one paragraph: enough for the mirror to
/// rebuild the (nested) lists from a flat node list. How many items a list
/// has, and which one this is, are NOT here: the mirror counts them, so an
/// Enter in a long list does not re-send every item.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yListItem {
    /// The list the item belongs to (`<w:numId>`). Neighbouring items with
    /// different ids are two lists (a restart, a bullet list right after a
    /// numbered one).
    pub num_id: u32,
    /// The item's level, 1–9 (`<w:ilvl>` + 1) — `aria-level`.
    pub level: u8,
    /// The marker as the page shows it (`"1."`, `"a)"`, `"•"`), symbol-font
    /// codes already read as their characters (issue #730).
    pub marker: String,
    /// Issue #1226 — an item of a checklist, and whether it is ticked. The
    /// mirror says so in words instead of [`Self::marker`], the sign of a box.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub checked: Option<bool>,
}

/// One styled text run within an accessibility paragraph — a `<span>` in the
/// mirror DOM, so screen readers can announce formatting boundaries.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yRun {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    /// Issue #203 — set on a footnote / endnote REFERENCE mark (whose
    /// `text` is then the note's display marker): the note region it
    /// links to. Absent on every other run — and off the wire, so a
    /// document without notes serializes exactly as before. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub note_ref: Option<A11yNoteRef>,
    /// Issue #215 — set on the run that stands in for an inline image's
    /// or inline text box's `U+FFFC` placeholder (`text` is then empty):
    /// the object it names. Absent on every other run — and off the
    /// wire, so a document without inline objects serializes exactly as
    /// before. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub object: Option<A11yObjectRef>,
    /// Issue #892 — the run is text of a link, and where that leads.
    /// Neighbouring runs of one link carry the same value. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub link: Option<A11yLink>,
    /// Issue #1323 — the text is part of a tracked change. Absent from text
    /// nobody has to decide on. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub change: Option<A11yChange>,
    /// Issue #1323 — the comments on the text: the ids of their regions
    /// ([`A11yComment::id`]). Additive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub comments: Vec<String>,
    /// Issue #1189 — the run is text of a word with a small text over it, and
    /// what that says. All runs of the word carry the same value. Additive.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub guide: Option<A11yGuide>,
    /// Issue #1362 — the languages of the text its letters do not tell
    /// (`fr-FR` of Latin ones, `fa-IR` of Arabic ones), as language tags, one
    /// for a kind of letters at most. Of an object: of its name. Additive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[tsify(optional)]
    pub languages: Vec<String>,
}

/// Issue #1189 — the small text over a word that says how it is read.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yGuide {
    /// Which of the words of its paragraph that have one it is: two of them
    /// beside each other are two, also where the texts are alike.
    pub word: u32,
    pub text: String,
}

/// Issue #892 — where a link in the accessibility mirror leads. Only what the
/// paragraph itself says: whether a place exists is asked when it is followed.
/// `tip` is the document's own tip for the link (issue #1092): no pointer
/// brings it up any more, so whoever does not see the card hears it here.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum A11yLink {
    /// An address outside the document that may be opened.
    Url {
        url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        tip: Option<String>,
    },
    /// The bookmark `name` of this document.
    Place {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        tip: Option<String>,
    },
    /// An address an editor does not open (a script, a local file).
    Blocked {
        address: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        tip: Option<String>,
    },
}

/// Table node — mirrored as `<table role="table">` in the DOM. PR 3b
/// keeps the block-level position (top-level index) as the addressing
/// scheme; nested-table support lands with the `BlockPath` migration.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yTable {
    /// Top-level block index of this table — pinned to its position in
    /// the document `Vec<Block>` so the TS shell can target it by
    /// `BlockPath::top(block_index)` for table mutations.
    pub block_index: u32,
    pub rows: Vec<A11yRow>,
}

/// Row in a table — `<tr role="row">`.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yRow {
    pub cells: Vec<A11yCell>,
    /// Issue #198 — one of the rows that head the table (Word's "Repeat as
    /// header row"): its cells name their columns. Additive.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[tsify(optional)]
    pub header: bool,
}

/// Cell in a row — `<td role="gridcell">`. `row_span` / `col_span` are
/// resolved at build time from `vMerge` / `gridSpan` so the DOM can stamp
/// `aria-rowspan` / `aria-colspan` directly. `nodes` holds what a block list
/// does, tables too (issue #198).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
pub struct A11yCell {
    pub row: u32,
    /// Issue #484 — the cell's first GRID column (the column table
    /// commands address), not its index in the row: a row after a
    /// `gridSpan` cell, or beside a `vMerge` run, skips columns.
    pub col: u32,
    pub row_span: u32,
    pub col_span: u32,
    pub nodes: Vec<A11yNode>,
}

/// One incremental patch to the mirrored accessibility tree (Backlog #10).
///
/// Patches in a delta apply in order against the current node list: a
/// `Shift` first, then every `Update`, `UpdateRegion` and `Rows`, then either the `Insert`s (ascending
/// index) or the `Remove`s — a prefix/suffix diff only ever grows or shrinks one contiguous
/// region, so a single delta never mixes inserts and removes — and last the
/// `Relabel`s, whose indices are therefore those of the final list.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum A11yPatch {
    /// Discard the whole mirror and rebuild it — the first delta from any
    /// engine instance (boot or post-recovery), where there is no prior tree
    /// to diff against.
    Replace { tree: A11yTree },
    /// Replace the node at `index` in place — its content or structure
    /// changed (the common case: a keystroke lands in one paragraph).
    Update { index: u32, node: A11yNode },
    /// Issue #216 — replace one region inside the node at `index`, a table or
    /// a header / footer part of which nothing else changed: the note or the
    /// text box whose [`A11yNote::id`] / [`A11yTextBox::id`] is `id`, wherever
    /// it stands in there. A letter typed in the note of a cell says that note,
    /// not its table.
    UpdateRegion {
        index: u32,
        id: String,
        node: A11yNode,
    },
    /// Issue #1071 — other rows in the table at `index`: `rows` stand where
    /// the `removed` ones from row `from` on stood. The cells of the rows
    /// behind them ([`A11yCell::row`]) move with the count.
    Rows {
        index: u32,
        from: u32,
        removed: u32,
        rows: Vec<A11yRow>,
    },
    /// Insert a new node at `index`, shifting later nodes down.
    Insert { index: u32, node: A11yNode },
    /// Remove the node at `index`, shifting later nodes up.
    Remove { index: u32 },
    /// Issue #758 — only the list MARKER of the `markers.len()` paragraph
    /// nodes from `index` on changed ([`A11yListItem::marker`]; all of them
    /// are list items). An Enter at the top of a numbered list renumbers
    /// every later item: this says so in a few bytes per item instead of
    /// re-sending their text.
    Relabel { index: u32, markers: Vec<String> },
    /// Issue #829 — body blocks came or went in front of the `count` nodes
    /// from `index` on, and nothing else about them changed: every block
    /// number they name moves by `by`. That is the `block_index` of a table
    /// that is one of these nodes, and the leading number of a text box's
    /// address ([`A11yTextBox::id`], the `object.id` of the run it is anchored
    /// in), wherever it stands inside them. An address that does not begin
    /// with a number (a box in a note, `footnote-1:0@5`) stays.
    Shift { index: u32, count: u32, by: i32 },
}

#[cfg(test)]
mod a11y_note_wire_tests {
    use super::*;

    /// Issue #616 - a paste's left-behind pictures are stable codes on the
    /// wire: `{ reason: "WEB_ADDRESS", count }`, one per reason.
    #[test]
    fn pictures_not_pasted_wire_shape() {
        let v = serde_json::to_value(vec![
            PictureNotPasted {
                reason: PictureSkipReason::TooLarge,
                count: 2,
            },
            PictureNotPasted {
                reason: PictureSkipReason::WebAddress,
                count: 1,
            },
        ])
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!([
                { "reason": "TOO_LARGE", "count": 2 },
                { "reason": "WEB_ADDRESS", "count": 1 },
            ])
        );
        for (reason, code) in [
            (PictureSkipReason::UnsupportedFormat, "UNSUPPORTED_FORMAT"),
            (PictureSkipReason::LinkedFile, "LINKED_FILE"),
            (PictureSkipReason::NoData, "NO_DATA"),
        ] {
            assert_eq!(
                serde_json::to_value(reason).unwrap(),
                serde_json::json!(code)
            );
        }
    }

    /// Issue #348 — an untyped error keeps its pre-#348 wire shape (no
    /// `kind` key) and an old payload decodes; a typed one carries `kind`.
    #[test]
    fn error_kind_is_additive_on_the_wire() {
        let plain = serde_json::to_value(Event::error("x")).unwrap();
        assert_eq!(
            plain,
            serde_json::json!({ "type": "ERROR", "message": "x" })
        );
        let back: Event = serde_json::from_value(plain).unwrap();
        assert!(matches!(back, Event::Error { kind: None, .. }));
        let typed = serde_json::to_value(Event::Error {
            message: "too big".into(),
            kind: Some(ErrorKind::PackageTooLarge),
            command: None,
        })
        .unwrap();
        assert_eq!(
            typed,
            serde_json::json!({ "type": "ERROR", "message": "too big", "kind": "PackageTooLarge" })
        );
        /* Issue #469 - the command name rides as an additive field. */
        let attributed = serde_json::to_value(
            Event::error("ApplyFormatting: no").with_command(|| "APPLY_FORMATTING".to_string()),
        )
        .unwrap();
        assert_eq!(attributed["command"], "APPLY_FORMATTING");
        assert!(typed.get("command").is_none(), "absent when None");
        let legacy: Event =
            serde_json::from_value(serde_json::json!({ "type": "ERROR", "message": "m" })).unwrap();
        assert!(matches!(legacy, Event::Error { command: None, .. }));
        /* Issue #427 - `ErrorKind::ALL` / `name()` agree with the wire. */
        let mut seen = std::collections::BTreeSet::new();
        for k in ErrorKind::ALL {
            let wire = serde_json::to_value(k).unwrap();
            assert_eq!(wire, serde_json::json!(k.name()), "{k:?}");
            assert!(seen.insert(k.name()), "duplicate {k:?}");
            let e = Event::error_kind(*k, "x");
            assert!(matches!(e, Event::Error { kind: Some(got), .. } if got == *k));
        }
        /* Issue #345 — the encrypted-package refusal. */
        let encrypted = serde_json::to_value(Event::Error {
            message: "locked".into(),
            kind: Some(ErrorKind::EncryptedDocument),
            command: None,
        })
        .unwrap();
        assert_eq!(encrypted["kind"], "EncryptedDocument");
        /* Issue #407 — the non-finite argument refusal. */
        let invalid = serde_json::to_value(Event::Error {
            message: "SetZoom: scale is NaN".into(),
            kind: Some(ErrorKind::InvalidArgument),
            command: None,
        })
        .unwrap();
        assert_eq!(invalid["kind"], "InvalidArgument");
        /* Issue #491 - the damaged-package refusal. */
        let unreadable = serde_json::to_value(Event::error_kind(
            ErrorKind::DocumentUnreadable,
            "OpenDocument: word/document.xml: a second root element near offset 12",
        ))
        .unwrap();
        assert_eq!(unreadable["kind"], "DocumentUnreadable");
    }

    /// Issue #347 — a layout degradation reason is SCREAMING_SNAKE_CASE on
    /// the wire, the spelling `layout::DegradeReason::as_str` documents.
    #[test]
    fn float_wrap_capped_is_a_layout_degrade_reason_on_the_wire() {
        let note = LayoutDegraded {
            reason: LayoutDegradeReason::FloatWrapCapped,
            page: None,
        };
        assert_eq!(
            serde_json::to_value(&note).unwrap(),
            serde_json::json!({ "reason": "FLOAT_WRAP_CAPPED", "page": null })
        );
        let back: LayoutDegraded =
            serde_json::from_value(serde_json::json!({ "reason": "FLOAT_WRAP_CAPPED", "page": 3 }))
                .unwrap();
        assert_eq!(back.reason, LayoutDegradeReason::FloatWrapCapped);
        assert_eq!(back.page, Some(3));
    }

    /// Issue #345 — protection modes spell `w:edit`; the typed refusal.
    #[test]
    fn protection_wire_shapes() {
        for (mode, wire) in [
            (ProtectionMode::ReadOnly, "readOnly"),
            (ProtectionMode::Comments, "comments"),
            (ProtectionMode::TrackedChanges, "trackedChanges"),
            (ProtectionMode::Forms, "forms"),
        ] {
            assert_eq!(serde_json::to_value(mode).unwrap(), wire);
            assert_eq!(mode.wire_name(), wire);
        }
        assert_eq!(ProtectionMode::ALL.len(), 4);
        let refused = serde_json::to_value(Event::Error {
            message: "protected".into(),
            kind: Some(ErrorKind::Protected),
            command: None,
        })
        .unwrap();
        assert_eq!(refused["kind"], "Protected");
    }

    /// Issue #406 — `DocumentLoaded.warnings` is additive: a clean open
    /// keeps the pre-#406 shape, an old payload decodes, and a degraded
    /// open carries PascalCase kinds with an optional `part` and a `count`
    /// that defaults to 1.
    #[test]
    fn document_loaded_warnings_are_additive_on_the_wire() {
        let clean = serde_json::to_value(Event::DocumentLoaded {
            paragraph_count: 3,
            warnings: vec![],
            substituted: vec![],
        })
        .unwrap();
        assert_eq!(
            clean,
            serde_json::json!({ "type": "DOCUMENT_LOADED", "paragraph_count": 3 })
        );
        let back: Event = serde_json::from_value(clean).unwrap();
        assert!(
            matches!(back, Event::DocumentLoaded { paragraph_count: 3, warnings, .. } if warnings.is_empty())
        );
        let degraded = serde_json::to_value(Event::DocumentLoaded {
            paragraph_count: 1,
            substituted: vec![],
            warnings: vec![
                ReadWarning {
                    kind: ReadWarningKind::MeasureClamped,
                    part: None,
                    detail: "w:pgMar/@w:top = \"99999\" → 31680 twips".into(),
                    count: 2,
                },
                ReadWarning {
                    kind: ReadWarningKind::NonCanonicalNamespaces,
                    part: Some("word/styles.xml".into()),
                    detail: "x".into(),
                    count: 1,
                },
            ],
        })
        .unwrap();
        assert_eq!(
            degraded,
            serde_json::json!({
                "type": "DOCUMENT_LOADED",
                "paragraph_count": 1,
                "warnings": [
                    { "kind": "MeasureClamped", "detail": "w:pgMar/@w:top = \"99999\" → 31680 twips", "count": 2 },
                    { "kind": "NonCanonicalNamespaces", "part": "word/styles.xml", "detail": "x", "count": 1 },
                ],
            })
        );
        let no_count: ReadWarning = serde_json::from_value(serde_json::json!({
            "kind": "InvalidMeasure",
            "detail": "d",
        }))
        .unwrap();
        assert_eq!(no_count.count, 1);
        assert_eq!(no_count.part, None);
    }

    /// Issue #485 - a repaired save carries its write notes; a clean one
    /// keeps the pre-#485 shape, and an old payload decodes with none.
    #[test]
    fn document_saved_notes_are_additive_on_the_wire() {
        let clean = serde_json::to_value(Event::DocumentSaved {
            bytes: vec![1, 2],
            size: 2,
            notes: vec![],
            format: DocFormat::Docx,
        })
        .unwrap();
        assert!(clean.get("notes").is_none(), "{clean}");
        let old: Event = serde_json::from_value(serde_json::json!({
            "type": "DOCUMENT_SAVED",
            "bytes": [1, 2],
            "size": 2,
        }))
        .unwrap();
        assert!(
            matches!(old, Event::DocumentSaved { notes, format: DocFormat::Docx, .. }
            if notes.is_empty())
        );
        let repaired = serde_json::to_value(Event::DocumentSaved {
            bytes: vec![],
            size: 0,
            notes: vec![
                SaveNote::ForbiddenCharactersReplaced { count: 3 },
                SaveNote::StaleMarkupClamped { markers: 1 },
                SaveNote::InlineWrapperWidened { count: 2 },
                SaveNote::MacrosLeftOut,
                SaveNote::SignatureRemoved,
                SaveNote::BindingsRemoved { count: 4 },
            ],
            format: DocFormat::Dotx,
        })
        .unwrap();
        assert_eq!(
            repaired["notes"],
            serde_json::json!([
                { "type": "FORBIDDEN_CHARACTERS_REPLACED", "count": 3 },
                { "type": "STALE_MARKUP_CLAMPED", "markers": 1 },
                { "type": "INLINE_WRAPPER_WIDENED", "count": 2 },
                { "type": "MACROS_LEFT_OUT" },
                { "type": "SIGNATURE_REMOVED" },
                { "type": "BINDINGS_REMOVED", "count": 4 },
            ])
        );
        assert_eq!(repaired["format"], "dotx");
        let back: Event = serde_json::from_value(repaired).unwrap();
        let Event::DocumentSaved { notes, .. } = back else {
            panic!("not a DocumentSaved");
        };
        assert_eq!(notes.len(), 6);
        assert_eq!(notes[0].kind(), SaveNoteKind::ForbiddenCharactersReplaced);
        assert_eq!(notes[1].count(), 1);
    }

    /// Issue #190 - an export that left something out says so on the reply;
    /// a complete one keeps the pre-#190 shape, and an old payload decodes
    /// with no notes.
    #[test]
    fn pdf_exported_notes_are_additive_on_the_wire() {
        let complete = serde_json::to_value(Event::PdfExported {
            bytes: vec![1, 2],
            pages: 3,
            notes: vec![],
        })
        .unwrap();
        assert_eq!(
            complete,
            serde_json::json!({ "type": "PDF_EXPORTED", "bytes": [1, 2], "pages": 3 })
        );
        let old: Event = serde_json::from_value(complete).unwrap();
        assert!(matches!(old, Event::PdfExported { notes, pages: 3, .. } if notes.is_empty()));
        let partial = serde_json::to_value(Event::PdfExported {
            bytes: vec![],
            pages: 1,
            notes: vec![
                ExportNote {
                    kind: ExportNoteKind::PictureFormatUnsupported,
                    count: 2,
                    formats: vec!["EMF".into(), "SVG".into()],
                    characters: vec![],
                    fonts: vec![],
                },
                ExportNote {
                    kind: ExportNoteKind::TextNotDrawable,
                    count: 7,
                    formats: vec![],
                    characters: vec!["\u{2714}".into()],
                    fonts: vec![],
                },
            ],
        })
        .unwrap();
        assert_eq!(
            partial["notes"],
            serde_json::json!([
                { "kind": "PictureFormatUnsupported", "count": 2, "formats": ["EMF", "SVG"] },
                { "kind": "TextNotDrawable", "count": 7, "characters": ["\u{2714}"] },
            ])
        );
        let back: Event = serde_json::from_value(partial).unwrap();
        assert!(matches!(back, Event::PdfExported { notes, .. } if notes.len() == 2));
    }

    /// Issue #579 - `ClipboardPayload.media` is additive: a text-only copy
    /// keeps the pre-#579 shape, an old payload decodes with no media.
    #[test]
    fn clipboard_media_is_additive_on_the_wire() {
        let text = serde_json::to_value(Event::ClipboardPayload {
            plain: "a".into(),
            html: "<p>a</p>".into(),
            docx_fragment: vec![],
            media: vec![],
            range: None,
            own_html: None,
            cut_html: None,
        })
        .unwrap();
        assert!(text.get("media").is_none(), "{text}");
        assert!(text.get("own_html").is_none(), "{text}");
        let old: Event = serde_json::from_value(serde_json::json!({
            "type": "CLIPBOARD_PAYLOAD",
            "plain": "a",
            "html": "<p>a</p>",
            "docx_fragment": [],
        }))
        .unwrap();
        assert!(matches!(old, Event::ClipboardPayload { media, .. } if media.is_empty()));
        let picture = serde_json::to_value(Event::ClipboardPayload {
            plain: String::new(),
            html: "<p><img/></p>".into(),
            docx_fragment: vec![],
            media: vec![ClipboardMedia {
                key: "nge_img_1".into(),
                content_type: "image/png".into(),
                data: vec![0x89, b'P'],
            }],
            range: None,
            own_html: None,
            cut_html: None,
        })
        .unwrap();
        assert_eq!(
            picture["media"],
            serde_json::json!([{ "key": "nge_img_1", "content_type": "image/png", "data": [137, 80] }])
        );
        let back: Event = serde_json::from_value(picture).unwrap();
        assert!(matches!(back, Event::ClipboardPayload { media, .. } if media.len() == 1));
    }

    /// Issue #364 - the tracked-deletion refusal is a typed error kind.
    #[test]
    fn tracked_deletion_refused_kind_is_on_the_wire() {
        let typed = serde_json::to_value(Event::Error {
            message: "DeleteRange: table".into(),
            kind: Some(ErrorKind::TrackedDeletionRefused),
            command: None,
        })
        .unwrap();
        assert_eq!(
            typed,
            serde_json::json!({
                "type": "ERROR",
                "message": "DeleteRange: table",
                "kind": "TrackedDeletionRefused"
            })
        );
    }

    /// Issue #387 — `CommentHighlights` is an unsolicited, additive event
    /// with per-comment rect lists (device px).
    #[test]
    fn comment_highlights_wire_shape() {
        let evt = serde_json::to_value(Event::CommentHighlights {
            highlights: vec![CommentHighlight {
                id: 3,
                author: "Ada".into(),
                resolved: false,
                rects: vec![Rect {
                    x: 10.0,
                    y: 20.0,
                    w: 30.0,
                    h: 12.0,
                }],
                rtl: false,
            }],
        })
        .unwrap();
        assert_eq!(
            evt,
            serde_json::json!({
                "type": "COMMENT_HIGHLIGHTS",
                "highlights": [{
                    "id": 3,
                    "author": "Ada",
                    "resolved": false,
                    "rects": [{ "x": 10.0, "y": 20.0, "w": 30.0, "h": 12.0 }]
                }]
            })
        );
        let back: Event = serde_json::from_value(evt).unwrap();
        assert!(matches!(back, Event::CommentHighlights { highlights } if highlights.len() == 1));
    }

    /// Issue #390 - `CheckpointState` is an unsolicited, additive event:
    /// a healthy state carries no `last_error` key, a failing one does.
    #[test]
    fn checkpoint_state_wire_shape() {
        let ok = serde_json::to_value(Event::CheckpointState {
            ok: true,
            failures: 0,
            last_error: None,
            journal_failing: false,
        })
        .unwrap();
        assert_eq!(
            ok,
            serde_json::json!({
                "type": "CHECKPOINT_STATE",
                "ok": true,
                "failures": 0,
                "journal_failing": false
            })
        );
        let failing = serde_json::to_value(Event::CheckpointState {
            ok: false,
            failures: 4,
            last_error: Some("QuotaExceededError".into()),
            journal_failing: true,
        })
        .unwrap();
        assert_eq!(
            failing,
            serde_json::json!({
                "type": "CHECKPOINT_STATE",
                "ok": false,
                "failures": 4,
                "last_error": "QuotaExceededError",
                "journal_failing": true
            })
        );
        // An older payload without `journal_failing` still decodes.
        let back: Event = serde_json::from_value(
            serde_json::json!({ "type": "CHECKPOINT_STATE", "ok": true, "failures": 0 }),
        )
        .unwrap();
        assert!(matches!(
            back,
            Event::CheckpointState {
                ok: true,
                journal_failing: false,
                ..
            }
        ));
    }

    /// Issue #502 - `CanvasContext` is an unsolicited, additive event; an
    /// older payload without the counters still decodes.
    #[test]
    fn canvas_context_wire_shape() {
        let lost = serde_json::to_value(Event::CanvasContext {
            lost_pages: vec![0, 3],
            losses: 2,
            restores: 1,
        })
        .unwrap();
        assert_eq!(
            lost,
            serde_json::json!({
                "type": "CANVAS_CONTEXT",
                "lost_pages": [0, 3],
                "losses": 2,
                "restores": 1
            })
        );
        let back: Event =
            serde_json::from_value(serde_json::json!({ "type": "CANVAS_CONTEXT" })).unwrap();
        assert!(matches!(
            back,
            Event::CanvasContext { lost_pages, losses: 0, restores: 0 } if lost_pages.is_empty()
        ));
    }

    /// Issues #758 / #628 — `heading` and `list` are additive: a plain
    /// paragraph keeps its exact old wire shape and an old payload decodes.
    #[test]
    fn heading_and_list_are_additive_on_the_wire() {
        let plain = A11yParagraph {
            direction: Direction::Ltr,
            resolved_direction: Direction::Ltr,
            heading: None,
            list: None,
            runs: Vec::new(),
        };
        let json = serde_json::to_value(&plain).unwrap();
        assert_eq!(
            json,
            serde_json::json!({ "direction": "Ltr", "resolved_direction": "Ltr", "runs": [] })
        );
        assert_eq!(
            serde_json::from_value::<A11yParagraph>(json).unwrap(),
            plain
        );
        let item = A11yParagraph {
            heading: Some(2),
            list: Some(A11yListItem {
                num_id: 3,
                level: 1,
                marker: "1.".into(),
                checked: None,
            }),
            ..plain
        };
        let json = serde_json::to_value(&item).unwrap();
        assert_eq!(json["heading"], 2);
        assert_eq!(
            json["list"],
            serde_json::json!({ "num_id": 3, "level": 1, "marker": "1." })
        );
        assert_eq!(serde_json::from_value::<A11yParagraph>(json).unwrap(), item);
        assert_eq!(
            serde_json::to_value(A11yPatch::Relabel {
                index: 4,
                markers: vec!["2.".into(), "3.".into()],
            })
            .unwrap(),
            serde_json::json!({ "type": "RELABEL", "index": 4, "markers": ["2.", "3."] })
        );
    }

    fn run(text: &str, note_ref: Option<A11yNoteRef>) -> A11yRun {
        A11yRun {
            text: text.into(),
            bold: false,
            italic: false,
            underline: false,
            note_ref,
            object: None,
            link: None,
            change: None,
            comments: Vec::new(),
            guide: None,
            languages: Vec::new(),
        }
    }

    /// Issue #1189 — and so does what stands over a word.
    #[test]
    fn a_guide_is_additive_on_the_wire() {
        let mut r = run("a", None);
        r.guide = Some(A11yGuide {
            word: 2,
            text: "x".into(),
        });
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(json["guide"], serde_json::json!({ "word": 2, "text": "x" }));
        assert_eq!(serde_json::from_value::<A11yRun>(json).unwrap(), r);
    }

    /// Issue #1323 — what a reviewer sees rides along only where it is.
    #[test]
    fn changes_and_comments_are_additive_on_the_wire() {
        let mut r = run("a", None);
        r.change = Some(A11yChange {
            kind: A11yChangeKind::MovedAway,
            author: "Sara".into(),
        });
        r.comments = vec!["comment-3".into()];
        let json = serde_json::to_value(&r).unwrap();
        assert_eq!(
            json["change"],
            serde_json::json!({ "kind": "MOVED_AWAY", "author": "Sara" })
        );
        assert_eq!(json["comments"], serde_json::json!(["comment-3"]));
        assert_eq!(serde_json::from_value::<A11yRun>(json).unwrap(), r);
        let thread = A11yNode::Comment(A11yComment {
            id: "comment-3".into(),
            author: "Sara".into(),
            text: "why".into(),
            resolved: false,
            replies: Vec::new(),
        });
        assert_eq!(
            serde_json::to_value(&thread).unwrap(),
            serde_json::json!({
                "kind": "COMMENT", "id": "comment-3", "author": "Sara", "text": "why"
            })
        );
    }

    /// Issue #203 — a run without a reference mark serializes exactly as
    /// before (no `note_ref` key), and an old payload deserializes.
    /// Issue #215 — same for `object`.
    #[test]
    fn plain_runs_keep_their_wire_shape() {
        let json = serde_json::to_string(&run("a", None)).unwrap();
        assert_eq!(
            json,
            r#"{"text":"a","bold":false,"italic":false,"underline":false}"#
        );
        let back: A11yRun = serde_json::from_str(&json).unwrap();
        assert_eq!(back, run("a", None));
    }

    /// Issue #215 — an image object reference rides the wire only when
    /// present, and `alt` is omitted (not `null`) when the picture has
    /// no `descr`/`name`.
    #[test]
    fn object_ref_rides_the_wire_only_when_present() {
        let mut r = run("", None);
        r.object = Some(A11yObjectRef {
            kind: A11yObjectKind::Image,
            id: "word/media/image2.png".into(),
            alt: Some("A flow diagram".into()),
        });
        let json = serde_json::to_string(&r).unwrap();
        assert!(
            json.contains(
                r#""object":{"kind":"IMAGE","id":"word/media/image2.png","alt":"A flow diagram"}"#
            ),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<A11yRun>(&json).unwrap(), r);

        let mut no_alt = run("", None);
        no_alt.object = Some(A11yObjectRef {
            kind: A11yObjectKind::TextBox,
            id: "0@5".into(),
            alt: None,
        });
        let json = serde_json::to_string(&no_alt).unwrap();
        assert!(
            json.contains(r#""object":{"kind":"TEXT_BOX","id":"0@5"}"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<A11yRun>(&json).unwrap(), no_alt);
    }

    #[test]
    fn note_nodes_round_trip() {
        let node = A11yNode::Note(A11yNote {
            note_kind: A11yNoteKind::Endnote,
            id: "endnote-2".into(),
            note_id: 2,
            marker: "i".into(),
            nodes: vec![],
        });
        let json = serde_json::to_string(&node).unwrap();
        assert!(json.starts_with(r#"{"kind":"NOTE""#), "{json}");
        assert_eq!(serde_json::from_str::<A11yNode>(&json).unwrap(), node);
        let r = run(
            "1",
            Some(A11yNoteRef {
                kind: A11yNoteKind::Footnote,
                id: "footnote-1".into(),
            }),
        );
        let json = serde_json::to_string(&r).unwrap();
        assert!(
            json.contains(r#""note_ref":{"kind":"Footnote","id":"footnote-1"}"#),
            "{json}"
        );
        assert_eq!(serde_json::from_str::<A11yRun>(&json).unwrap(), r);
    }

    /// Issue #474 — the theme origin rides on the existing font-source
    /// struct additively: `false` is skipped on the wire (the pre-#474
    /// shape), an old payload decodes as `false`, `true` spells its slot.
    #[test]
    fn font_source_theme_origin_wire_shape() {
        let plain = BridgeFontSources {
            latin: FontSource::Substituted,
            complex_script: FontSource::Style,
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_value(plain).unwrap(),
            serde_json::json!({ "latin": "Substituted", "complex_script": "Style" })
        );
        let old: BridgeFontSources = serde_json::from_value(
            serde_json::json!({ "latin": "Theme", "complex_script": "Default" }),
        )
        .unwrap();
        assert!(!old.latin_from_theme && !old.complex_script_from_theme);
        let themed = BridgeFontSources {
            latin: FontSource::Substituted,
            latin_from_theme: true,
            latin_stand_in: Some("Carlito".into()),
            ..Default::default()
        };
        let wire = serde_json::to_value(&themed).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({ "latin": "Substituted", "complex_script": "Default",
                "latin_from_theme": true, "latin_stand_in": "Carlito" })
        );
        assert_eq!(
            serde_json::from_value::<BridgeFontSources>(wire).unwrap(),
            themed
        );
    }

    /// Issue #329 — `substituted` is additive on `FontLoaded` /
    /// `DocumentLoaded`: an empty list keeps the pre-#329 wire shape, an
    /// old payload decodes, and a substitution spells its slot by name;
    /// `FontSource::Substituted` is a new variant name.
    #[test]
    fn font_substitution_wire_shapes() {
        let loaded = Event::DocumentLoaded {
            paragraph_count: 3,
            warnings: vec![],
            substituted: vec![],
        };
        assert_eq!(
            serde_json::to_value(&loaded).unwrap(),
            serde_json::json!({ "type": "DOCUMENT_LOADED", "paragraph_count": 3 })
        );
        let old: Event = serde_json::from_value(
            serde_json::json!({ "type": "FONT_LOADED", "id": "amiri", "metrics": {
                "units_per_em": 1000, "ascent": 1.0, "descent": 0.5, "leading": 0.0,
                "cap_height": 0.6, "x_height": 0.4 } }),
        )
        .unwrap();
        assert!(matches!(old, Event::FontLoaded { ref substituted, .. } if substituted.is_empty()));
        let with = serde_json::to_value(Event::DocumentLoaded {
            paragraph_count: 1,
            warnings: vec![],
            substituted: vec![FontSubstitution {
                family: "Calibri".into(),
                slot: FontSlot::Latin,
                substitute: "Carlito".into(),
                substitute_id: "carlito".into(),
                metric_compatible: true,
            }],
        })
        .unwrap();
        assert_eq!(
            with["substituted"],
            serde_json::json!([{ "family": "Calibri", "slot": "Latin", "substitute": "Carlito",
                "substitute_id": "carlito", "metric_compatible": true }])
        );
        assert_eq!(
            serde_json::to_value(FontSource::Substituted).unwrap(),
            "Substituted"
        );
    }
}
