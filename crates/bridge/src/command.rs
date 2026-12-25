//! `Command` — messages the TypeScript client sends to the engine.

use serde::{Deserialize, Serialize};
use tsify_next::Tsify;

use crate::common::{
    Alignment, BlockPath, BridgeColumn, BridgePageMargins, BridgeWatermark, ChartData, Color,
    ControlValue, Direction, DocFormat, EmphasisMark, FontPriority, FormattingMarkNames,
    ImageWrapMode, Ligatures, LogicalPos, LogicalRange, PaperSize, PictureFraming, PictureOffset,
    PictureSize, Point, Rect, RendererDowngrade, StyleKind, TextBoxHop, ThemeColor, UnderlineStyle,
    VerticalScript,
};
use crate::event::ProtectionMode;
use crate::paragraph::ParagraphPropertiesPatch;
use crate::password::{Password, ProtectionSeal};
use crate::review::{ChangeTarget, MarkupView};
use crate::shape::{ShapeLookPatch, ShapePreset};
use crate::table::{
    CellMarginSides, ParagraphSortKey, TableAlignment, TableAutoFit, TableAxis, TableCellsPatch,
    TableColumnsPatch, TableLine, TableRowsPatch, TableSortKey, TableStyleOptions, TableWidth,
    TextSeparator,
};

/// A command issued to the engine. Serialized internally-tagged
/// (`{ "type": "INSERT_TEXT", ... }`).
///
/// `tsify-next` renders `Option<T>` as `T | undefined`; TS callers must pass
/// `undefined`, never `null`.
///
/// Issue #964 — an absent `at` / `range` is the engine's OWN caret or
/// selection when the command's turn comes (engine-wasm `live_place`), and
/// `ErrorKind::NoSelection` when there is none. A control sends none: its copy
/// of the selection is one reply behind.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[tsify(into_wasm_abi, from_wasm_abi)]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Command {
    // ===================================================================
    // Phase 1 PoC commands.
    // TODO: Deprecate in Phase 3 — superseded by the §4 schema below once the
    // RequestPaint render pipeline lands. Kept now so the visual-diff goldens
    // and test harnesses stay 100% green.
    // ===================================================================
    /// Liveness probe; engine replies with `Event::Pong`.
    Ping,

    /// Parse and register a TTF/OTF font buffer under `id`. No bytes: the font
    /// `id` is taken away (issue #1307).
    LoadFont {
        id: String,
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        bytes: Vec<u8>,
    },

    /// Rasterize and paint a single glyph by character (no shaping).
    RasterizeGlyph {
        font_id: String,
        ch: String,
        px_size: f32,
    },

    /// Shape `text` with `font_id` via rustybuzz, then rasterize each glyph.
    ShapeAndRasterize {
        text: String,
        font_id: String,
        direction: String,
        px_size: f32,
    },

    /// Layout + paint a paragraph onto a synthesized A4 page, caching the
    /// layout config so later edits auto-repaint.
    RenderPage {
        text: String,
        font_id: String,
        base_direction: String,
        px_size: f32,
        line_height: f32,
        align: String,
        /// Device-pixel ratio. The engine lays out + paints the page scaled by
        /// this so HiDPI canvases stay crisp; `None` ⇒ 1.0 (the golden suite).
        device_pixel_ratio: Option<f32>,
    },

    /// Insert `text` into the in-engine document. `at == None` inserts
    /// at the engine's LIVE caret (issue #53 — interactive typing
    /// passes `None` so a keystroke racing a click's hit-test can
    /// never land at a stale UI-side position); when no selection
    /// exists (the Phase-1 harness), `None` keeps the historical
    /// append-at-end contract and emits `TextInserted`.
    InsertText {
        at: Option<LogicalPos>,
        text: String,
    },

    /// Pop one snapshot off the undo stack; repaints.
    Undo,
    /// Re-apply one snapshot from the redo branch; repaints.
    Redo,

    /// Replace the in-engine document with one parsed from a `.docx` blob.
    LoadDocx {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        bytes: Vec<u8>,
    },

    /// Serialize the in-engine document to a freshly-packed `.docx` blob.
    SaveDocx,

    // ===================================================================
    // Phase 2 schema — PHASE_2_BRIDGE_MEMORY.md §4.
    // ===================================================================
    /* Lifecycle */
    /// Initialize the engine surface for a canvas.
    Init {
        canvas_id: u32,
        dpi: f32,
        locale: String,
        capabilities: ClientCapabilities,
    },
    /// Restore engine state from a snapshot plus a tail of replay commands
    /// (issue #85). `snapshot` is an `engine::snapshot` envelope produced by
    /// [`Command::Snapshot`] — empty means "no base snapshot, replay the
    /// tail onto a fresh document". The engine restores the snapshot, then
    /// replays `log_tail` in order through the normal command path with
    /// painting suppressed, and answers `Event::Recovered`.
    Recover {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        snapshot: Vec<u8>,
        log_tail: Vec<Command>,
        /// Issue #99 — the shell forced this generation off its probed
        /// GPU backend after a crash loop. The engine does not act on it
        /// (the worker already constructed the Canvas2D engine); it echoes
        /// it on `Event::Recovered.renderer_downgrade` so the downgrade is
        /// reported by the same event that reports the renderer.
        #[serde(default)]
        #[tsify(optional)]
        renderer_downgrade: Option<RendererDowngrade>,
        /// Issue #212 — the detached source package for a `snapshot`
        /// taken with `Command::Snapshot.detach_package`: the
        /// `Event::Snapshot.package` bytes whose `package_hash` the
        /// snapshot records. Re-attached when its hash matches; absent or
        /// mismatched, the recovered session saves through the minimal-
        /// package writer (the pre-#134 fallback). Ignored for a snapshot
        /// that carries its package inline.
        #[serde(default, with = "serde_bytes")]
        #[tsify(type = "Uint8Array", optional)]
        package: Option<Vec<u8>>,
    },
    /// Issue #85 — serialize the whole engine session (document tree +
    /// styles + stories + undo window + selection + layout config) into a
    /// versioned `engine::snapshot` envelope; replies `Event::Snapshot`.
    /// Read-only: never logged, never replayed. `seq` is echoed back so the
    /// worker can stamp the persisted row with the event-log position the
    /// snapshot was taken at (the engine itself has no notion of log
    /// sequence).
    Snapshot {
        seq: Option<u64>,
        /// Issue #212 — leave the opened `.docx`'s retained source package
        /// (`DocumentTree::source_package`, #134) OUT of `bytes`: the
        /// snapshot records only its content hash
        /// (`Event::Snapshot.package_hash`) and the caller stores the
        /// package once per document, handing it back on
        /// `Command::Recover.package`. `false`/absent keeps the package
        /// inline — a self-contained snapshot, as before.
        #[serde(default)]
        #[tsify(optional)]
        detach_package: Option<bool>,
        /// Issue #212 — with `detach_package`: the package hash the caller
        /// already stores. When it matches, `Event::Snapshot.package` is
        /// omitted (the bytes are only shipped when the package changed).
        #[serde(default)]
        #[tsify(optional)]
        known_package_hash: Option<String>,
        /// Issue #1150 — leave the pictures and the package's larger parts
        /// OUT of `bytes` (and out of the detached package) too: the reply
        /// names them (`Event::Snapshot.parts`), and the caller stores each
        /// once, by its name (`Engine::part_to_store`), and hands them back
        /// before `Command::Recover` (`Engine::hand_over_part`).
        /// `false`/absent: they are in `bytes`, each once.
        #[serde(default)]
        #[tsify(optional)]
        detach_parts: Option<bool>,
    },
    /// Tear down the engine and release resources.
    Dispose,
    /// Animation/heartbeat tick.
    Tick {
        now_ms: f64,
    },

    /* Document I/O */
    OpenDocument {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        bytes: Vec<u8>,
        format: DocFormat,
        name: Option<String>,
        /// Issue #221 — host-chosen fallbacks for the two settings OOXML
        /// never carries an element for (`engine::DefaultPageSize`, issue
        /// #109; the widow/orphan `<w:widowControl>` default, issue #179).
        /// Both were crate-level knobs on `format_docx::
        /// read_docx_with_settings` with no bridge surface — an embedding
        /// host (a Letter-locale product, or one that wants the strict
        /// ECMA-376 "absent means not applied" widow-control reading)
        /// could not reach them. `#[serde(default)]` + `None` (the
        /// pre-#221 shape, and every field of [`DocumentDefaults`] left
        /// unset) reproduces `read_docx` byte-for-byte — this stays
        /// **zero-copy**: `bytes` is still the one `Transferable` in the
        /// command, `defaults` is a few scalar fields riding the same
        /// structured-clone envelope, not a second buffer. A separate
        /// `Command::SetDocumentDefaults` applied before the next
        /// `OpenDocument` was considered and rejected: it would let the
        /// two commands race out of order through the worker's queue (a
        /// `SetDocumentDefaults` that lands after a concurrently-issued
        /// `OpenDocument` silently opens with the WRONG fallback), and it
        /// would need its own persisted "sticky until changed" state on
        /// `Engine` for every later `OpenDocument` to consult — exactly
        /// the kind of implicit cross-command state issue #53 / #64 spent
        /// effort removing from the caret path. A field on `OpenDocument`
        /// itself is atomic with the open it configures and needs no new
        /// engine-side state.
        #[serde(default)]
        #[tsify(optional)]
        defaults: Option<DocumentDefaults>,
        /// Issue #348 — overrides for the reader's resource limits
        /// (`format_docx::PackageLimits`: part / package byte budgets,
        /// entry count, XML depth / element count). `None` (and every
        /// field left unset) keeps the defaults sized to the worker budget.
        /// A package past a limit is refused with `Event::Error { kind:
        /// PackageTooLarge }`.
        #[serde(default)]
        #[tsify(optional)]
        limits: Option<PackageLimitsOverride>,
        /// Issue #345 — the password of an encrypted `.docx` (MS-OFFCRYPTO
        /// agile or standard) or `.doc` (issue #582). Without one such a file
        /// answers `Event::Error { kind: EncryptedDocument }`; a wrong one
        /// `kind: WrongPassword`. Ignored for a file without a password and
        /// the text formats. Additive (`None` = the pre-#345 shape) and NEVER
        /// journaled: the worker strips it before the command reaches the
        /// event log. A later save writes the file with it again (issue
        /// #445, [`crate::Event::DocumentPassword`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        password: Option<Password>,
    },
    SaveDocument {
        format: DocFormat,
    },
    ExportPdf {
        conformance: PdfConformance,
        /// Issue #937 — whether the page colour goes into the file. `None` (a
        /// caller that does not say) is yes: an exported document looks as on
        /// the screen. File > Print says no unless the user wants it on paper;
        /// text without a colour of its own is black there then, whatever the
        /// page's colour is.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        page_background: Option<bool>,
    },
    /// Issues #338 / #399 — leave the open document for a new blank one
    /// (File > New and File > Close are the same command): one empty
    /// paragraph, a fresh undo stack, no retained package, no name.
    ///
    /// `defaults` is the host's page setup for the blank page (the same
    /// [`DocumentDefaults`] it hands to [`Command::OpenDocument`]), so a
    /// host that works on US Letter gets a Letter page. Additive: a
    /// journal row or a caller that says only `{ "type":
    /// "CLOSE_DOCUMENT" }` decodes with `None` = the engine default (A4).
    CloseDocument {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        defaults: Option<DocumentDefaults>,
    },

    /* Editing */
    DeleteRange {
        range: LogicalRange,
    },
    ReplaceRange {
        range: LogicalRange,
        text: String,
    },
    /// Apply a character-formatting patch. `range: None` resolves to
    /// the engine-owned live selection (the authoritative one — mirrors
    /// `InsertText`'s caret handling), so a stale UI-side selection
    /// mirror can never misbind formatting. Pass an explicit range only
    /// for a genuine override.
    ApplyFormatting {
        range: Option<LogicalRange>,
        attrs: TextAttrsPatch,
    },
    /// Issue #286 — flip one character attribute, computing the target
    /// state ENGINE-side (the shell never reads its mirrored toolbar
    /// state, which lags the engine's `SelectionChanged` reply at
    /// typing speed). Binds to the engine-owned live selection:
    /// - collapsed caret: reads the effective style the next keystroke
    ///   would produce (the #276 typing rule + any armed pending style,
    ///   i.e. exactly `SelectionChanged.attrs_at_caret`) and arms the
    ///   inverse as pending (sticky) formatting;
    /// - ranged selection: Word's rule — a flag that is mixed across the
    ///   range turns ON; otherwise the range's first character decides,
    ///   and the result applies to the whole range like `ApplyFormatting`.
    ///
    /// `underline_style` is the style used when underline turns ON
    /// (default `Single`); ignored for every other attribute. No
    /// selection replies `Event::Error`, like `ApplyFormatting`.
    ToggleFormatting {
        attr: FormattingToggle,
        #[serde(default)]
        #[tsify(optional)]
        underline_style: Option<UnderlineStyle>,
    },
    /// Break the paragraph at the caret (replacing any non-empty
    /// selection). Issue #64 — `at == None` splits at the engine's LIVE
    /// caret (interactive Enter passes `None`, so a keystroke racing a
    /// click can never carry the UI mirror's stale position). An explicit
    /// `at` is consulted only when no selection exists (API / harness
    /// callers); `None` with no selection at all replies `Event::Error`.
    SplitParagraph {
        at: Option<LogicalPos>,
    },
    /// Insert a picture (`fit`: its natural size, or shrunk to the text
    /// column / page) in the story being edited, one undo step. Issue #897 —
    /// without an `at` it goes where typing would go: at the engine's caret,
    /// in place of a selection (issue #613). An `at` that is an end of the
    /// live selection says the same (journals of before hold it); any other
    /// `at` inserts there and leaves the selection where it is. `more` are
    /// further pictures, each behind the one before (several files dropped
    /// at once). A selected picture in the line they take the place of, also
    /// one that was only just put in (issue #965, as in Word for the web).
    /// `pasted`: they come off the clipboard, and like every paste they take
    /// the place of any object, where an insert goes behind a shape, a text
    /// box and a picture that floats.
    InsertImage {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        image: ImageBlob,
        fit: ImageFit,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        more: Vec<ImageBlob>,
        #[serde(default)]
        #[tsify(optional)]
        pasted: bool,
    },
    /// Issue #44 — overwrite the display extent (`<wp:extent>`) of the
    /// inline image anchored at `(path, at)`. `at` is the `U+FFFC`
    /// sentinel byte offset the image occupies in its paragraph (its
    /// `InlineObject.at`). Dimensions are EMU (914400/inch) — the model's
    /// native unit, threaded straight to the writer. Drives the canvas
    /// resize handles and the numeric size control. Issue #191 — of a turned
    /// picture they are its UNROTATED frame's; its crop, rotation and mirror
    /// stay as they are.
    ResizeImage {
        path: BlockPath,
        at: u32,
        width_emu: i64,
        height_emu: i64,
        /// Issue #206 — the text-box story `path` is rooted in (the
        /// `ImageRect.story` of the picture); empty / absent ⇒ the body.
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #69 — reposition the FLOATING (`<wp:anchor>`) image anchored
    /// at `(path, at)`: both positioning axes become fixed EMU offsets
    /// (`<wp:posOffset>`) inside their CURRENT reference frames
    /// (`relativeFrom` is preserved; an `<wp:align>` / percentage
    /// placement is replaced, and `simplePos` is switched off — exactly
    /// what Word does the moment an aligned object is dragged). Drives the
    /// body-drag of the image overlay. Replies `Event::Error` when the
    /// address holds no floating image — inline images flow with the text
    /// and have no free position.
    MoveImage {
        path: BlockPath,
        at: u32,
        offset_h_emu: i64,
        offset_v_emu: i64,
        /// Issue #206 — the text-box story `path` is rooted in (the
        /// `ImageRect.story` of the picture); empty / absent ⇒ the body.
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #82 — how the text goes with the picture anchored at
    /// `(path, at)` (Word's "Wrap Text" menu). Of a floating one the side
    /// rule, the distances and an existing wrap polygon are kept. Issue #137
    /// — from the line of text to floating the picture stays where it stands
    /// on the page, its anchor at its place in the text; with
    /// `ImageWrapMode::Inline` a floating one goes to its anchor. Refused
    /// (`UnsupportedHere`) where `ImageRect::can_float` is `false`.
    SetImageWrap {
        path: BlockPath,
        at: u32,
        wrap: ImageWrapMode,
        /// Issue #206 — the text-box story `path` is rooted in (the
        /// `ImageRect.story` of the picture); empty / absent ⇒ the body.
        #[serde(default)]
        story: Vec<TextBoxHop>,
        /// Issue #137 — where a picture that leaves the line of text stood,
        /// from its column's left edge and its paragraph's top. The engine
        /// measures it; a crash-recovery journal carries it, since a replay
        /// has no layout. Leave it out.
        #[serde(default)]
        #[tsify(optional)]
        place: Option<PictureOffset>,
    },

    /* Selection */
    SetSelection {
        range: LogicalRange,
        caret: LogicalPos,
    },
    ExtendSelection {
        to: LogicalPos,
        modifier: SelectionModifier,
    },
    SelectAll,
    /// Move the caret one step (Backlog #14). With `extend: true` the anchor
    /// stays put — the gesture extends the selection. The engine tracks an
    /// ideal-x on `SelectionState` so vertical motion through short lines
    /// keeps its column; horizontal motion resets it.
    MoveCaret {
        direction: MoveDirection,
        extend: bool,
    },

    /* IME */
    /// Start an IME composition. Issue #64 — `at == None` anchors the
    /// composition at the engine's LIVE caret (what `HiddenInput` sends);
    /// an explicit `at` is honoured verbatim for API callers.
    BeginComposition {
        at: Option<LogicalPos>,
    },
    UpdateComposition {
        text: String,
        target_range: Option<LogicalRange>,
    },
    EndComposition {
        commit: bool,
    },

    /* View */
    SetViewport {
        rect: Rect,
    },
    /// Issue #239 — sent before the engine's first `RenderPage`, this is
    /// queued (`Event::ZoomPending`) rather than dropped; `RenderPage`
    /// composes it into the fresh layout config it builds.
    SetZoom {
        scale: f32,
    },
    /// Post-boot devicePixelRatio change (monitor move / browser zoom).
    /// Replaces the boot device scale (`devicePixelRatio × 4/3`) and
    /// recomposes the effective scale with the user zoom untouched —
    /// unlike `SetZoom`, which owns the user-zoom factor. Issue #239 —
    /// same pre-`RenderPage` queuing as `SetZoom`.
    SetDeviceScale {
        scale: f32,
    },
    /// Issue #906 — give the document the engine ALREADY holds a layout
    /// config: `RenderPage` without its page. A document opened while the
    /// shell was still loading its fonts is parsed and installed, but an
    /// engine without a layout config lays out and paints nothing; the
    /// shell used to end its boot with `RenderPage`, which installed the
    /// config AND the start page over the opened document. The fields are
    /// `RenderPage`'s; a queued `SetZoom` / `SetDeviceScale` is folded in
    /// the same way (issue #239), and an engine that has a config already
    /// keeps its user zoom. Not a document change (`CommandMeta`: a view
    /// command), so it neither starts a session nor touches the
    /// unsaved-changes state. Answers `SelectionChanged` (`Pong` when there
    /// is no caret yet).
    SetLayoutConfig {
        font_id: String,
        base_direction: String,
        px_size: f32,
        line_height: f32,
        align: String,
        device_pixel_ratio: Option<f32>,
    },
    RequestPaint {
        viewport: Rect,
        dirty: Option<Rect>,
    },
    /// Audit gap C.H1 — viewport-culled lazy pagination. The TS shell
    /// asks the engine to extend its lazy layout down to `target_y` (in
    /// layout pixels at the current device scale, measured from the
    /// document top). Issued on scroll-near-bottom + on click /
    /// PageDown that would land beyond the laid-out region. The reply
    /// is a fresh `Painted` event whose `is_full_layout` flips `true`
    /// when the extend exhausted every remaining block, or stays
    /// `false` when the budget was hit again.
    ExpandLayout {
        target_y: f32,
    },

    /* Fonts / resources */
    UnloadFont {
        id: String,
    },

    /* Telemetry */
    RequestStats,

    // ===================================================================
    // Phase 4 schema — PHASE_4_HEADLESS_UI.md §7.
    // Additive: the frozen §4 schema carries selection commands keyed by
    // `LogicalPos` but no pixel→logical path. These supply it.
    // ===================================================================
    /// Hit-test a canvas pixel to a logical document position. The engine
    /// replies with [`crate::Event::HitResult`]; selection is not mutated.
    HitTest {
        at: Point,
    },

    /// Phase 6c — hit-test for the multi-canvas DOM architecture. `at` is
    /// in the clicked page's LOCAL device-pixel coords (origin at page
    /// top-left). The engine adds the page's accumulated top offset in
    /// document space, so the TS shell routes pointer events from N
    /// independent `<canvas>` elements without any offset math of its
    /// own. Replies with `Event::HitResult` like `HitTest`, and says where a
    /// caret there would be drawn.
    HitTestInPage {
        page: u32,
        at: Point,
    },

    /// Issue #53 — single-hop caret placement: hit-test the page-local
    /// pixel AND set the collapsed selection in ONE serialized dispatch,
    /// replying with `Event::SelectionChanged`. Replaces the shell's
    /// two-hop `HitTestInPage` → `SetSelection` for plain clicks: the
    /// awaited round-trip between those two opened a window where a
    /// fast keystroke's `InsertText` entered the worker queue ahead of
    /// the `SetSelection` and executed against the stale caret.
    PlaceCaretAtPoint {
        page: u32,
        at: Point,
    },

    /// Issue #64 — single-hop selection EXTENSION: hit-test the
    /// page-local pixel (same coordinate contract as
    /// [`Command::PlaceCaretAtPoint`]) and move the caret there keeping
    /// the anchor, in ONE serialized dispatch; replies
    /// `Event::SelectionChanged`. Replaces the shell's two-hop
    /// `HitTestInPage` → `ExtendSelection` for drag and shift-click, so a
    /// keystroke posted right after a shift-click executes against the
    /// extended selection.
    ExtendSelectionToPoint {
        page: u32,
        at: Point,
    },

    /// Issue #44 — query every inline image's on-canvas rectangle +
    /// resize address. A pure read; replies with `Event::ImageRects`.
    /// The shell issues it after paints to position the resize-handle
    /// overlay and to hit-test clicks against images.
    GetImageRects,

    /// Select the word under a canvas pixel (double-click). The engine
    /// updates the selection and replies with `Event::SelectionChanged`.
    SelectWordAt {
        at: Point,
    },

    /// Select the whole paragraph under a canvas pixel (triple-click).
    /// Selection runs from byte 0 to the paragraph's length.
    SelectParagraphAt {
        at: Point,
    },

    /// Select the whole cell content under a canvas pixel
    /// (quadruple-click inside a table). The engine resolves the hit
    /// position's owning cell; if found, selection runs from offset 0
    /// of the cell's first paragraph to `text.len()` of its last.
    /// When the hit lands outside any cell, the command falls back to
    /// `SelectAll` so quadruple-click in the body still has a useful
    /// meaning (UX_BEHAVIOR_SPEC §I.3).
    SelectCellAt {
        at: Point,
    },

    /// Delete relative to the caret (Backspace / Delete). If the selection
    /// is non-empty it is deleted; otherwise one grapheme — or one word when
    /// `by_word` — is removed in the `forward` direction. The frozen
    /// `DeleteRange` needs explicit positions a document-blind UI cannot
    /// compute for a collapsed caret; this supplies the caret-relative path.
    DeleteAtCaret {
        forward: bool,
        by_word: bool,
    },

    /// Request an incremental accessibility delta — the engine diffs the
    /// document against its last broadcast and replies with
    /// `Event::AccessibilityTreeDelta` (§10, Backlog #10). The worker issues
    /// this after every document mutation to keep the mirror DOM synced.
    RequestAccessibilityDelta,

    /// Snapshot the current selection for the clipboard — the engine replies
    /// with `Event::ClipboardPayload` (PHASE_4_HEADLESS_UI.md §12).
    /// Issue #57 — `include_docx` (absent ⇒ `true`) gates the `.docx`
    /// fragment ZIP build: the shell's debounced clipboard prefetch passes
    /// `false` (it only needs `plain` + `html` for the synchronous
    /// `setData` path) and receives an empty `docx_fragment`.
    GetSelectionAsClipboard {
        #[serde(default)]
        #[tsify(optional)]
        include_docx: Option<bool>,
    },

    /// Paste plain text at the caret, replacing any non-empty selection.
    PastePlain {
        text: String,
    },

    // ===================================================================
    // Backlog sprint 1 — editor UX. Additive: paragraph alignment (Backlog
    // #9). Sticky/pending formatting (Backlog #11) reuses `ApplyFormatting`
    // over a collapsed caret and needs no new command.
    // ===================================================================
    /// Set the paragraph alignment of every paragraph the `range` spans. A
    /// real edit — pushes undo and reflows — but the selection is preserved.
    SetParagraphAlign {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        align: Alignment,
    },

    /// Phase 9c — set the paragraph base direction (`<w:bidi>`) of
    /// every paragraph the `range` spans. Direction defines logical
    /// text flow and punctuation placement; alignment is a separate
    /// concern (visual anchoring). Word ties them implicitly via the
    /// direction-relative `Start` / `End` alignment tokens — flipping
    /// direction automatically swaps which visual edge those resolve
    /// to. A real edit (undo + reflow); selection preserved.
    SetParagraphDirection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        direction: Direction,
    },

    // ===================================================================
    // Backlog sprint 7 — interoperability (Backlog #12). Additive: rich
    // HTML paste. Copy/cut keep using `GetSelectionAsClipboard`, whose
    // `ClipboardPayload` reply now also carries the `html` + `docx_fragment`.
    // ===================================================================
    /// Paste HTML at the caret, replacing any non-empty selection. The engine
    /// parses the markup into styled paragraphs (`engine::html`) and splices
    /// them in, in the story being edited too (issue #1084) — the rich
    /// counterpart of [`Command::PastePlain`]. Issue #1125 — `media` are
    /// pictures the HTML shows and does not hold; one it does not show, or
    /// whose bytes are none, is left out and said
    /// ([`crate::PictureNotPasted`]).
    PasteHtml {
        html: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        media: Vec<PastedPicture>,
    },

    // ===================================================================
    // Phase 5 PR 3 — table mutation commands. `at` / `table_path` are
    // `BlockPath`s. Issue #175 — `table_path` addresses a table at ANY
    // depth (a table nested in a cell is `[Block(t), Cell{r,c}, Block(n)]`)
    // and the command acts on that table itself. Issue #484 — every `col`
    // (and `from_col` / `to_col`) is a GRID column of that table (the
    // `<w:tblGrid>` index), never a row's cell index (`PathStep::Cell`
    // counts cells); a merged cell is addressed by any grid column of its
    // span. On a table without `gridSpan` the two coincide. The caret's
    // cell in these coordinates is `SelectionChanged.cell_properties.
    // address`. Every command flips `Table.dirty = true` so the writer
    // regenerates the table on save.
    // ===================================================================
    /// Insert an empty `rows × cols` table at the block position `at`:
    /// `at`'s last `Block` step indexes the body (a one-step path) or,
    /// issue #563, the table cell its earlier steps address at any depth
    /// (a caret in a cell nests the table there). The block at that index
    /// slides down; a paragraph follows the table in its container.
    InsertTable {
        at: BlockPath,
        rows: u32,
        cols: u32,
    },
    DeleteTable {
        path: BlockPath,
    },
    /// Insert a row at the given `row` index, on the named `side`.
    /// Sprint 2 (UI Edition) hotfix — replaces the previous
    /// `after_row: u32` shape that could not express "insert before
    /// row 0" without `0u32 - 1` underflow on the wire.
    InsertRow {
        table_path: BlockPath,
        row: u32,
        side: InsertSide,
    },
    DeleteRow {
        table_path: BlockPath,
        row: u32,
    },
    /// Insert a GRID column beside grid column `col`, on the named `side`
    /// (`Before`: the new column takes index `col`; `After`: `col + 1`).
    /// See [`Command::InsertRow`] for the same hotfix rationale. Issue
    /// #484 — a cell whose `gridSpan` straddles the new column widens by
    /// one; every other row gets a fresh cell there. To insert beside a
    /// merged cell, pass its last grid column with `After` (its first with
    /// `Before`).
    InsertColumn {
        table_path: BlockPath,
        col: u32,
        side: InsertSide,
    },
    /// Delete GRID column `col`. Issue #484 — a merged cell spanning it
    /// narrows by one; a one-column cell there is removed.
    DeleteColumn {
        table_path: BlockPath,
        col: u32,
    },
    /// Merge the rectangle `from_row..=to_row` by `from_col..=to_col`
    /// (either corner order). Issue #471 - the columns are LOGICAL GRID
    /// columns (the `<w:tblGrid>` index a cell starts at), which is the
    /// cell index only while no row holds a `gridSpan` cell. The rectangle
    /// must contain every merged region (`gridSpan` / `vMerge`) it touches
    /// in full - those are absorbed; one it only partly covers is refused
    /// with `ErrorKind::UnsupportedHere` (Word refuses it too) and the
    /// document is untouched. A corner past the table is `OutOfRange`.
    MergeCells {
        table_path: BlockPath,
        from_row: u32,
        from_col: u32,
        to_row: u32,
        to_col: u32,
    },
    /// Split the merged cell that visually owns grid position `(row,
    /// col)` (issue #484 — any column of its span, any row of its `vMerge`
    /// run) back into one-column cells.
    SplitCell {
        table_path: BlockPath,
        row: u32,
        col: u32,
    },
    /// Shade the cell that visually owns grid position `(row, col)`
    /// (issue #484); `None` clears the shading.
    SetCellShading {
        table_path: BlockPath,
        row: u32,
        col: u32,
        color: Option<Color>,
    },
    /// Phase 5 PR 3b — set the per-edge border strokes of the cell that
    /// visually owns grid position `(row, col)` (issue #484). Any unset
    /// edge clears that edge, one the table or its style draws included
    /// (issue #864); the cell-level enum has no `inside_h` / `inside_v`
    /// (those apply only at table level).
    SetCellBorders {
        table_path: BlockPath,
        row: u32,
        col: u32,
        borders: BridgeCellBorders,
    },
    /// Issue #79 — patch the properties of the table at `table_path`
    /// (any depth, like every table command — #175): the table's own and,
    /// since issue #864, those of a range of rows, of grid columns and of
    /// a rectangle of cells. Every `None` field of the patch leaves that
    /// property untouched. Flips the table dirty (one undo step for the
    /// whole patch) and replies `Event::SelectionChanged` — its
    /// `cell_properties.table_bidi_visual` reflects the new state.
    SetTableProperties {
        table_path: BlockPath,
        patch: TablePropertiesPatch,
    },
    /// Sprint 2 (UI Edition) — set the multi-column layout of the sections
    /// `at` says (issue #998, see [`Command::SetPageSetup`]). `count == 1`
    /// collapses to single
    /// column (gutter ignored); `count >= 2` enables snake-flow
    /// pagination at the given `gutter_pt`. The engine writes
    /// `Section.columns` and the paginator picks the change up on
    /// the next reflow. Issue #729 — `count` is Word's `1 ..= 45`,
    /// refused `OutOfRange` outside it. Issue #812 — columns the section
    /// already has push no undo step.
    SetColumns {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        count: u8,
        gutter_pt: f32,
        /// Issue #705 — columns of their OWN widths (Word's dialog with
        /// "Equal column width" off): one entry per column in reading
        /// order, its width and the space after it. The list decides the
        /// number of columns (`count` is then only range-checked); empty /
        /// absent, or a single entry, is `count` equal columns. Stored
        /// scaled to the section's text width.
        #[serde(default)]
        cols: Vec<BridgeColumn>,
        /// Issue #705 — Word's "Line between" (`<w:cols w:sep>`);
        /// `None` keeps what the section has.
        #[serde(default)]
        #[tsify(optional)]
        separator: Option<bool>,
    },
    /// Word's `Ctrl+Enter` — a manual page break (U+000C FORM FEED, saved as
    /// `<w:br w:type="page"/>`) at the caret, in place of a non-empty
    /// selection. The paragraph is split there as Enter splits it, and a
    /// paragraph that holds only the break goes between the halves, with
    /// their direct spacing and nothing else of them (issue #1041, measured
    /// in Word for the web); the caret goes to the start of the second half,
    /// on the next page. One undo step; recorded in review mode. Without `at`
    /// it goes to the engine's own caret (the interactive form: the shell's
    /// copy of the caret lags a click); an explicit `at` counts when nothing
    /// is selected. In a header or footer it stays in the paragraph and ends
    /// its line (issue #1302). Rejected with `Event::Error` inside a table
    /// cell, a note and a text box.
    InsertPageBreak {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
    },
    /// Phase 3 (#40) — insert a REAL section break at `at`, else at the start
    /// of the live selection (Word puts the break in front of what is
    /// selected; issue #964). The
    /// paragraph splits there; the text before it becomes the
    /// tail of a new section carrying a copy of the covering section's
    /// full `<w:sectPr>` payload, and the following section begins per
    /// `kind` (Word semantics: `<w:type>` describes how the section it
    /// opens starts relative to the previous one). Distinct from
    /// `InsertPageBreak`, which inserts a manual page break (FORM FEED)
    /// inside the current section. Without an `at` it goes in front of the
    /// selected text (Word). Rejected with `Event::Error` when `at`
    /// sits inside a table cell (Word-parity there is deferred).
    InsertSectionBreak {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        kind: SectionBreakKind,
    },
    /// Phase 3 (#39) / issue #70 — enter header/footer editing for the
    /// band the double-clicked page `page` (0-based) DISPLAYS: the
    /// page's role (Default / First / Even) picks which slot is
    /// edited. The engine stashes the body selection and resolves the
    /// (section, area, role) reference through §17.10.3 inheritance:
    /// a resolved part (own or inherited) is edited IN PLACE — edits
    /// appear on every page that resolves to it, Word's linked-editing
    /// semantics; only when NO section in the chain has a part does
    /// the engine materialize an empty one, in the section the chain
    /// begins with (issue #1220).
    /// [`Command::SetHeaderFooterLink`] forks/relinks explicitly.
    /// `SelectionChanged.editing_story` reports the active story
    /// (rid + role + linked state).
    EnterHeaderFooter {
        page: u32,
        area: HeaderFooterArea,
        /// Issue #708 — the band `page` resolved to (its section and
        /// role), which only the LAID-OUT document can tell. Absent from
        /// a live dispatch (the engine reads the layout); the event log
        /// records it (`Engine::journal_entry`), so a replay on an engine
        /// without layout enters — and, for a blank chain, materializes —
        /// exactly the band the live session did.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        slot: Option<HeaderFooterSlot>,
    },
    /// Phase 3 (#39) — leave header/footer editing and restore the
    /// stashed body selection (clamped if the body changed under it).
    ExitHeaderFooter,
    /// Issue #70 — Word's "Link to Previous" toggle for the ACTIVE
    /// story's (section, area, role) slot. `linked: false` (unlink)
    /// copies the currently-resolved part into a fresh private part
    /// owned by the story's section; `linked: true` (relink) clears
    /// the section's own slot so it inherits again (Event::Error on
    /// the first section — nothing precedes it). Story-scoped:
    /// rejected outside header/footer editing.
    SetHeaderFooterLink {
        linked: bool,
    },
    /// Issue #74 — toggle `<w:titlePg/>` ("different first page") on
    /// the covering section: the active story's section when a story
    /// is open, else the caret's. The first page of that section then
    /// displays the First-role band (blank until one is authored).
    SetTitlePage {
        enabled: bool,
        /// Issue #750 — with a header or footer open, the band its page
        /// shows after the switch. Only the layout can tell: absent from a
        /// live dispatch, filled in by the event log, as in
        /// [`Command::EnterHeaderFooter`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        slot: Option<HeaderFooterSlot>,
    },
    /// Issue #74 — document-wide `<w:evenAndOddHeaders/>` toggle
    /// (settings.xml). Even-NUMBERED pages then display Even-role
    /// bands (blank until authored).
    SetEvenOddHeaders {
        enabled: bool,
        /// As in [`Command::SetTitlePage`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        slot: Option<HeaderFooterSlot>,
    },
    /// Issue #43 — author a dynamic field at `at` (body paragraph or
    /// header/footer story; rejected with `Event::Error` inside table
    /// cells — the cell reader cannot round-trip fields yet). The
    /// engine splices placeholder text + the field overlay; layout
    /// resolves the live value per page.
    InsertField {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        kind: FieldKind,
    },
    /// Issue #80 — author a footnote referenced at `at` (a paragraph of
    /// the body or of a table cell in it, #131; rejected with
    /// `Event::Error` while a story is being edited). The engine splices the reference
    /// anchor, creates the note story (one paragraph opening with the
    /// self-mark), renumbers every later marker, and ENTERS the new
    /// note so typing lands in it — `SelectionChanged.editing_story`
    /// reports `area: Footnote`. `ExitHeaderFooter` returns to the body
    /// at the reference.
    InsertFootnote {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
    },
    /// Issue #80 — endnote twin of [`Command::InsertFootnote`]; the note
    /// collects at section / document end per `<w:endnotePr><w:pos>`.
    InsertEndnote {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
    },
    /// Issue #83 — insert a floating text box anchored at `at` (a paragraph
    /// of the body or of a table's cell; rejected with `Event::Error` in a
    /// table inside a table and while a story is being edited).
    /// `width_emu` × `height_emu` is the
    /// shape extent (914400 EMU per inch). The box gets Word's "Draw Text
    /// Box" defaults — white fill, 0.75 pt black outline, square wrap,
    /// column / paragraph-relative at zero offset — and the engine ENTERS
    /// its story so typing lands in it: `SelectionChanged.editing_story`
    /// reports `area: TextBox`. A click outside the box (or
    /// `ExitHeaderFooter`) returns to the body; a click inside any text
    /// box enters its story.
    InsertTextBox {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        width_emu: i64,
        height_emu: i64,
    },
    /// Issue #43 — install the render-time date DATE fields resolve
    /// against. The worker injects today's date right after INIT (the
    /// engine core never reads a wall clock — determinism for tests
    /// and byte-stable exports) and, issues #793 / #751, the issue time of
    /// every command that evaluates fields right before that command
    /// (`CommandMeta::reads_clock`), journalled with it. Month/day are 1-based. Issue #77 —
    /// the optional clock component (`hour` 0–23 + `minute`) is what
    /// TIME fields resolve against; both absent keeps TIME cached.
    /// Issue #695 — `second` (0–59, additive) feeds the `s` / `ss`
    /// picture items; it rides the clock (ignored without `hour` +
    /// `minute`), and a picture that needs it keeps its cached result
    /// when it is absent. Issue #127 — `utc_offset` (additive): how many
    /// minutes this clock is ahead of UTC, in which a file writes when it
    /// was made and saved; without it a save writes neither.
    SetRenderDate {
        year: i32,
        month: u32,
        day: u32,
        #[serde(default)]
        #[tsify(optional)]
        hour: Option<u32>,
        #[serde(default)]
        #[tsify(optional)]
        minute: Option<u32>,
        #[serde(default)]
        #[tsify(optional)]
        second: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        utc_offset: Option<i32>,
    },
    /// Issue #77 — F9: re-resolve every field in the document (body +
    /// every header/footer part) and stamp the live values into the
    /// model as ONE undo step. Page-dependent kinds read the current
    /// full pagination; the rest read the render environment.
    UpdateFields,
    /// Issue #77 — Alt+F9: toggle the field-code view. While enabled
    /// every field PAINTS its `{ INSTRUCTION }` code in place of the
    /// result (body + stories). Logical positions (`LogicalPos` in
    /// every command and in `SelectionChanged.range`) stay SOURCE
    /// positions — the engine maps them onto the displayed code text
    /// for pixel geometry only, which the atomic-field invariant makes
    /// exact (a caret is never strictly inside a field in either view).
    /// A pure display state — never persisted, never saved.
    SetFieldCodeView {
        enabled: bool,
    },
    /// Issue #77 — replace the instruction (field code) of the field
    /// the caret at `at` addresses (strictly inside, ending at, or
    /// starting at `at`; see `SelectionChanged.field_at_caret`). The
    /// cached result stays until the next update (Word parity); the
    /// selection is preserved. Rejected with `Event::Error` when `at`
    /// addresses no field or `instruction` is blank. Body or story.
    SetFieldInstruction {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        instruction: String,
    },
    /// Issues #862 / #448 — give the content control (or the legacy form
    /// field) at `at` a value: tick a check box, choose a list item, set
    /// a date. `at` is any position inside the control or at its edge
    /// (`SelectionChanged.control.range` names it). The engine writes the
    /// content as Word does — the state's own glyph and font, the item's
    /// display text, the date in the control's format, language and
    /// calendar — as ONE undo step, and none when the control already has
    /// that value. Typing into a control is ordinary typing. Refused with
    /// `NoSuchTarget` (no control of that kind there), `InvalidArgument`
    /// (no such item, no such day) or `ControlContentLocked`. Body or
    /// story.
    ///
    /// Issue #1490 — without `at` it is what a click does to a check box:
    /// the one the last `PlaceCaretAtPoint` hit is ticked
    /// ([`ControlValue::Check`]), and where that hit none nothing happens
    /// (`Pong`). So it can be sent when the button comes up, right behind the
    /// press, before anybody knows what was hit.
    SetControlValue {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        value: ControlValue,
    },
    /// Issue #81 — insert a Table of Contents at `at` (a paragraph of the
    /// body or, issue #1147, of a table cell, outside other TOCs): before
    /// the paragraph when the caret is at its start, after it at its end,
    /// else the paragraph splits. The result is generated immediately from
    /// the document's headings with live page numbers; `UpdateFields` (F9)
    /// regenerates it. Rejected with `Event::Error` inside a
    /// header/footer/note story or an existing TOC.
    InsertToc {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        #[serde(default)]
        switches: TocSwitches,
    },
    /// Sprint 2 (UI Edition) — set `<w:pPr><w:pBdr>` on every
    /// paragraph the range spans. Mirrors `SetCellBorders` over the
    /// paragraph-border model that shipped in Sprint 5. Pass an
    /// all-edges-`None` `BridgeCellBorders` to clear the borders.
    ///
    /// Issue #657 — `edges`: what the command is about. An edge outside it
    /// stays exactly as each paragraph has it, whatever `borders` says; an
    /// edge inside it is what `borders` says (absent there: no line).
    /// Absent: the four sides, and `between` when `borders` names one.
    SetParagraphBorders {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        borders: BridgeCellBorders,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        edges: Option<BorderEdges>,
    },
    /// Sprint 4 (UI Edition) — set `<w:pgMar>` on the sections `at` says
    /// (issue #998, see [`Command::SetPageSetup`]). All four edges in points
    /// (1 pt = 1/72 inch).
    SetPageMargins {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        top_pt: f32,
        right_pt: f32,
        bottom_pt: f32,
        left_pt: f32,
    },
    /// Sprint 4 (UI Edition) — turn the page of the sections `at` says
    /// (issue #998, see [`Command::SetPageSetup`]): `<w:pgSz>` width and
    /// height change places and the margins turn with the paper (issue #974,
    /// Word's rule): to landscape the left one comes out on top, the top one
    /// on the right, and back again. A page that lies that way already stays.
    SetPageOrientation {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        orientation: PageOrientation,
    },
    /// Issue #705 — Word's Page Setup > Layout > "Section direction": the
    /// reading direction of the sections `at` says (`<w:sectPr><w:bidi/>`;
    /// issue #998, see [`Command::SetPageSetup`]). Their columns run right to left; no
    /// paragraph changes direction (that is
    /// [`Command::SetParagraphDirection`]).
    SetSectionDirection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        direction: Direction,
    },
    /// Issue #865 — Word's Layout > Page Borders (`<w:sectPr>
    /// <w:pgBorders>`): change the page borders of the section containing
    /// `at` and give the result to the pages `pages` names; "this section"
    /// is every one the selection touches when there is no `at` (issue #998,
    /// see [`Command::SetPageSetup`]). Where the lines
    /// stand stays each section's own (`w:offsetFrom`, `w:space`); a
    /// section without borders gets Word's 24 pt from the page's edge.
    /// Pages that have these borders already push no undo step. Review mode
    /// records it with the section (issue #967).
    SetPageBorders {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        borders: PageBordersPatch,
        #[serde(default)]
        pages: PageBorderPages,
    },
    /// Issue #865 — Word's Layout > Line Numbers (`<w:sectPr>
    /// <w:lnNumType>`): number the lines of the sections `at` says (issue
    /// #998, see [`Command::SetPageSetup`]), or
    /// stop (absent `numbering`).
    SetLineNumbering {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        #[serde(default)]
        #[tsify(optional)]
        numbering: Option<LineNumberingPatch>,
    },
    /// Issue #865 — Word's "Suppress for Current Paragraph"
    /// (`<w:suppressLineNumbers>`): keep every paragraph the range reaches
    /// out of the line numbering, or count its lines again. Direct
    /// paragraph formatting, recorded in review mode like any other.
    SuppressLineNumbers {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        suppress: bool,
    },
    /// Issue #865 — Word's Drop Cap (`<w:framePr w:dropCap>`): give the body
    /// paragraph at `at` (its text, or the letter it has dropped already) a
    /// drop cap, change the one it has, or put the letter back
    /// (`DropCapKind::None`). The letter moves into a framed paragraph of its
    /// own in front of the text; every position keeps its character. What
    /// the paragraph has already pushes no undo step. Refused where there can
    /// be none (`Event::SelectionChanged.drop_cap` says so before) and with
    /// review mode on (`ErrorKind::CannotTrackChange`).
    SetDropCap {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        drop_cap: BridgeDropCap,
        /// How large the letter came out, which only the loaded FONTS can
        /// tell. Absent from a live dispatch; the event log records it
        /// (`Engine::journal_entry`), so a replay on an engine without fonts
        /// makes the same letter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        measured: Option<DropCapMeasure>,
    },
    /// Issues #874 / #610 — Word's Page Setup > OK: everything the user
    /// changed there as ONE change of the document, one undo step. A part
    /// left out (or already so) stays as it is; when every part is, there
    /// is no step. `paper`, `orientation`, `direction`, `margins` and
    /// `vertical_alignment` are those of its sections, each as in the command
    /// that sets it alone. Refused as a whole (`OutOfRange`) when the margins leave no
    /// text area on a page as it will lie.
    ///
    /// Issue #998 — which sections every page setup command changes: with
    /// `at` the one containing it, else every one the live selection touches
    /// (a caret: its own), in one undo step. While a header or footer is
    /// open it is the section of its page (issue #1113). `apply_to` can name a
    /// part of the document instead (issue #1076): it gets the section breaks
    /// it needs in the same step, tracked in review mode.
    SetPageSetup {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        /// Word's "Apply to".
        #[serde(default, skip_serializing_if = "PageSetupScope::is_default")]
        #[tsify(optional)]
        apply_to: PageSetupScope,
        /// New paper; the page keeps the way it lies (`orientation` turns
        /// it) and its margins.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        paper: Option<PaperSize>,
        #[serde(default)]
        #[tsify(optional)]
        orientation: Option<PageOrientation>,
        #[serde(default)]
        #[tsify(optional)]
        direction: Option<Direction>,
        #[serde(default)]
        #[tsify(optional)]
        margins: Option<BridgePageMargins>,
        /// Word's "Multiple pages: Mirror margins" (settings.xml
        /// `<w:mirrorMargins/>`), of the whole DOCUMENT: `left_pt` /
        /// `right_pt` of every section are its inside / outside margins.
        #[serde(default)]
        #[tsify(optional)]
        mirror_margins: Option<bool>,
        /// Issue #1080 — Word's Layout > "Vertical alignment"
        /// (`<w:sectPr><w:vAlign>`). Additive.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        vertical_alignment: Option<PageVerticalAlignment>,
    },
    /// Sprint 5 (UI Edition) — toggle list membership on every
    /// paragraph the range spans. `Off` clears `list_item`;
    /// `Bullet` / `Number` make every paragraph a level-0 item of a list
    /// of that kind (`DocumentTree::toggle_list_on_range`): issue #689 —
    /// Word's rule, the list of the paragraph just before the range (else
    /// one the range's own paragraphs are in, else the one just after it)
    /// when it has that kind, otherwise a NEW list (a fresh `<w:num>` over
    /// the stock abstract definition, which repeated toggles reuse). Issue
    /// #1478 — where every paragraph is an item below the first level, that
    /// level of its list gets the kind instead, as from
    /// [`Command::SetListFormat`]
    /// (`DocumentTree::list_button_changes_list`). Issue
    /// #690 — a toggle that changes nothing (`Off` on plain text, a kind
    /// on that list's own level-0 items) takes no undo step.
    ToggleList {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        kind: ListKind,
    },
    /// Issue #42 — demote (`delta: 1`) or promote (`delta: -1`) the
    /// outline level (`<w:numPr><w:ilvl>`) of every list paragraph the
    /// range spans. No-op on paragraphs with no `list_item`. Clamped to
    /// Word's nine stock outline levels (`0..=8`) engine-side. Issue #672
    /// — a change that moves no level takes no undo step. The Tab key
    /// reaches it through [`Command::TabKey`].
    ChangeListLevel {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        delta: i8,
    },
    /// Issue #768 — move the WHOLE list the paragraph at `at` is in by
    /// `delta` indent steps (one step = the gap between the item's level's
    /// text indent and the next level's): every level of the list's
    /// numbering definition moves, every item keeps its level. Word's Tab
    /// at the start of a list's FIRST item (there is no item to nest it
    /// under) — the Tab key reaches it through [`Command::TabKey`]. A list
    /// sharing its abstract definition with another gets its own copy
    /// first, so no other list moves. A step left stops where a level's
    /// first line would leave the text area. Answers the selection with no
    /// undo step when nothing moves (not a list item, at the edge).
    ShiftListIndent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        delta: i8,
    },
    /// Issue #744 — Word's "Restart at 1" / "Continue Numbering" on the
    /// list item at `at`; see [`ListNumbering`]. The item and every later
    /// paragraph of its list (numbering order, table cells included) move
    /// together, each keeping its level. One undo step; none (the
    /// selection answered) when nothing changes — `at` is in no list, a
    /// restart on the item that already starts its list, a continue with
    /// no previous list of the same kind.
    SetListNumbering {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        mode: ListNumbering,
    },
    /// Sprint 6 (UI Edition) — set `<w:pPr><w:ind>` on every
    /// paragraph the range spans. All values in points. Negative
    /// `first_line_pt` populates `<w:hanging>`; non-negative
    /// populates `<w:firstLine>` (Word's mutually-exclusive
    /// semantics — engine handles the swap). Issue #863 — an absent side
    /// stays what each paragraph has.
    SetParagraphIndent {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        start_pt: Option<f32>,
        end_pt: Option<f32>,
        first_line_pt: Option<f32>,
    },
    /// Sprint 6 (UI Edition) — set line spacing as a multiplier of
    /// single-line height (1.0 = single, 1.5 = one-and-a-half,
    /// 2.0 = double). Multiplier `<= 0.0` clears the line-height
    /// override (paragraph inherits the renderer default).
    SetLineSpacing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        multiplier: f32,
    },
    /// Issue #815 — set the space above (`<w:spacing w:before>`) and / or
    /// below (`w:after`) every paragraph the range reaches, in points
    /// (0 ..= 1584). `None` leaves that gap as it is; `0` is a value (it
    /// holds the style's gap off). A command that changes nothing takes no
    /// undo step.
    SetParagraphSpacing {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        before_pt: Option<f32>,
        after_pt: Option<f32>,
    },
    /// Sprint 6 (UI Edition) — set `<w:pPr><w:shd w:fill>` paragraph
    /// background colour. `None` clears the shading.
    SetParagraphShading {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        color: Option<Color>,
    },
    /// Sprint 7 (UI Edition) — toggle the engine's tracked-changes
    /// RECORDING flag. Implemented in Sprint 14 (#14): while enabled,
    /// every text-mutation handler gates its work into a tracked
    /// revision (`<w:ins>`/`<w:del>`), and the live flag rides back
    /// on `Event::SelectionChanged.is_tracking_changes`.
    ToggleTrackChanges {
        enabled: bool,
    },
    /// Sprint 7 (UI Edition) — accept a tracked-change revision
    /// addressed by top-level `block` index + byte `start` + byte
    /// `end`. Insert+Accept keeps text; Delete+Accept removes it.
    /// Issue #304 — accepting either half of a tracked move resolves the
    /// whole move (every move revision sharing its `move_name`).
    AcceptRevision {
        block: u32,
        start: u32,
        end: u32,
        /// Issue #304 — the stable id `revisions_snapshot()` lists the
        /// revision under (`revision_id`). When present it alone
        /// addresses the revision — so the outer of two wrappers over one
        /// range is reachable — and `block` / `start` / `end` are
        /// ignored; an id that names no revision any more (already
        /// resolved, its text edited) is a no-op. Absent: the range
        /// addresses it, as before.
        #[serde(default)]
        #[tsify(optional)]
        revision_id: Option<u32>,
    },
    /// Sprint 7 (UI Edition) — reject a tracked-change revision.
    /// Insert+Reject removes text; Delete+Reject keeps it. Issue #304 —
    /// rejecting either half of a tracked move rejects the whole move.
    RejectRevision {
        block: u32,
        start: u32,
        end: u32,
        /// Issue #304 — see `AcceptRevision.revision_id`.
        #[serde(default)]
        #[tsify(optional)]
        revision_id: Option<u32>,
    },
    /// Issue #262 — accept EVERY tracked change of the body (table cells
    /// included) in document order, as one undo step: deletions and move
    /// sources lose their text, insertions and move destinations keep
    /// it, and a deleted (or moved-away) paragraph mark merges its
    /// paragraph with the next. A document without revisions is a no-op
    /// (no undo step).
    AcceptAllRevisions,
    /// Issue #262 — reject every tracked change of the body, as one undo
    /// step: insertions and move destinations lose their text, a tracked
    /// formatting change restores its recorded style, and an inserted
    /// (or moved-in) paragraph mark merges its paragraph with the next.
    RejectAllRevisions,
    /// Sprint 7 (UI Edition) — insert a new `<w:comment>` anchored
    /// to `range`. Engine assigns a fresh sequential `w:id`.
    InsertComment {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        text: String,
        author: String,
    },
    /// Sprint 7 (UI Edition) — delete a comment by id. Issue #1166 — what
    /// names a comment by its id (this, resolving, replying, editing)
    /// touches no text, so it works while a header, a note or a text box is
    /// open.
    DeleteComment {
        id: u32,
    },
    /// Sprint 11 (#13) — the tab stops every paragraph the range spans is
    /// to show, its style's among them (issue #1073): the engine stores
    /// what the paragraph has to say itself. Empty `stops`: none (the
    /// default 0.5-inch grid). The Ruler dispatches this ONCE on
    /// `pointerup` after a drag — never continuously on `pointermove` —
    /// so one user action produces exactly one undo entry.
    SetTabStops {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        stops: Vec<BridgeTabStop>,
    },
    /// Sprint 14 (#14) — UI calls this when the user enters their
    /// review identity; the engine stamps every new tracked revision
    /// with these values. Default `author = "You"` + ISO 8601
    /// `date = ""` (engine fills `Date.now()` at stamp time) when
    /// unset. `author` is the OOXML `w:author` attribute.
    SetReviewIdentity {
        author: String,
        date: String,
        /// Issue #831 — `date` is the time of the next command alone: what a
        /// crash recovery sends in front of a command that recorded something,
        /// so that the replay records it at the same time.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[tsify(optional)]
        next_only: bool,
    },
    /// Sprint 12 (#11) — apply (or detach when `None`) a paragraph
    /// style on every paragraph the range spans. The engine sets
    /// `Paragraph.style_id` and recomputes the resolved `props` view
    /// (`style_cascade(style_id) ∪ direct_overrides`); pre-existing
    /// `direct_overrides` are preserved verbatim. Issue #801 — a style
    /// with a character half (`<w:link>`: every heading) applied to PART
    /// of one paragraph formats that text through its half
    /// ([`Command::ApplyCharacterStyle`]), as Word does. Issue #748 — `range: None`
    /// binds to the engine-owned live selection (a keyboard shortcut
    /// never reads the shell's lagging mirror), like `ApplyFormatting`.
    /// Issue #747 — the paragraphs' text takes the style: direct
    /// character formatting covering most of a paragraph is removed.
    /// Issue #785 — a Word built-in style the document lacks (`Heading1`,
    /// `Title`, …) is materialized from Word's definition.
    ApplyStyle {
        range: Option<LogicalRange>,
        style_id: Option<String>,
    },
    /// Sprint 7 (UI Edition) — toggle the `resolved` flag on a
    /// comment. Round-trips through `word/commentsExtended.xml`
    /// (Sprint 9 — `<w15:commentEx w15:done>`).
    ResolveComment {
        id: u32,
        resolved: bool,
    },
    /// Issue #27 — append a threaded reply to the comment with
    /// `parent_id`. The reply is anchored to the parent's range (Word
    /// anchors replies on the same span) and the engine mints the new
    /// sequential `w:id`. Unknown `parent_id` → `Event::Error`.
    /// Threading round-trips through `word/commentsExtended.xml`
    /// (`<w15:commentEx w15:paraIdParent>`).
    ReplyToComment {
        parent_id: u32,
        text: String,
        author: String,
    },

    /// Issue #21 — mutate an existing style DEFINITION and re-cascade
    /// every dependent paragraph (assignment stays `ApplyStyle`). Issue
    /// #801 — or a character style's (its run properties, name and parent;
    /// it has no paragraph properties); the two halves of a linked style
    /// change together. Issue #1262 — one of Word's own the document does not
    /// define yet is defined with its change. Another unknown `style_id` replies
    /// `Event::Error`.
    ModifyStyle {
        style_id: String,
        properties: BridgeStyleProperties,
    },

    /// Issue #472 — declare the default face(s) per script: the shell's
    /// answer to "which loaded face shapes Latin text that names no font",
    /// instead of whichever face sorts first by id (a dual-script Amiri
    /// won Latin). **Replaces** the whole table, so one call after the
    /// boot fonts load is complete and idempotent; a recovered engine
    /// starts with an empty table and the shell re-sends it. Ids that are
    /// not loaded yet are skipped when a stack is built, so the call may
    /// precede or follow the `LoadFont`s. Replies
    /// `Event::FontPriorityApplied` with the EFFECTIVE lists. Changes
    /// which face lays out text, so the layout caches are dropped; like
    /// `LoadFont` it does not repaint - the shell does once fonts are in.
    SetFontPriority {
        priorities: Vec<FontPriority>,
    },

    /// Epic #555 row 22, issue #598 — select whole UNITS (words or
    /// paragraphs) from the one under `from` to the one under `to`, both in
    /// page `page`'s LOCAL device pixels (like `ExtendSelectionToPoint`).
    /// The shell posts it at the second (word) / third (paragraph) press
    /// with `from == to` — exactly the unit under the pointer, a word with
    /// its trailing spaces (clean-room cursor memo §6) — and on every drag
    /// move after it with `from` kept at that press, so the drag grows by
    /// whole units: forward the first unit's start is the anchor and the
    /// caret the far end of the unit under `to`; back past the first unit
    /// its END is the anchor, so the first unit always stays selected.
    /// Stateless — both units are re-resolved from the points (against
    /// the layout, so the event log records the resolved selection
    /// instead, issue #708). Replies `SelectionChanged`.
    SelectUnitsInPage {
        page: u32,
        from: Point,
        to: Point,
        unit: SelectionUnit,
    },
    /// Issue #708 — the event-log form of a selection move resolved
    /// against the layout (a click, a drag, a double / triple click, an
    /// arrow key; `bridge::JournalForm::Resolved`): put back the
    /// selection SESSION the engine encoded right after the live command
    /// (`Engine::journal_entry`) — anchor + caret + kind, the active
    /// story and the body selection stashed behind it, the armed sticky
    /// style, the #489 mark selection, the BiDi caret affinity and the
    /// #555 line hint. Replay needs no layout, so the caret-relative edits
    /// after it land where they did live. `state` is the engine's own
    /// versioned envelope (`engine::snapshot`, like a snapshot's), opaque
    /// to the shell; it is validated like a restored snapshot (a story
    /// that no longer resolves exits to the body, every position is
    /// clamped) and an unreadable one is refused (`InvalidArgument`,
    /// nothing changed). Worker / journal only — not on the facade.
    /// Replies `SelectionChanged`.
    RestoreSelection {
        #[serde(with = "serde_bytes")]
        #[tsify(type = "Uint8Array")]
        state: Vec<u8>,
    },
    /// Issue #664 — the Tab key (`shift`: Shift+Tab), resolved by the
    /// ENGINE against its live selection. The shell used to pick the
    /// command and its range from its mirror of the last
    /// `SelectionChanged`, which lags the queue: Enter then Tab demoted
    /// the PREVIOUS list item. Resolution (`Engine::resolve_tab_key`,
    /// before any gate, so the story / protection / text rules are the
    /// resolved command's):
    /// - issue #768 (Word, oracle E2 / E3 / M2 / M3) — the caret at the
    ///   START of a list item (offset 0), or a selection from an item's
    ///   start or over several paragraphs: Tab → `ChangeListLevel
    ///   { delta: 1 }` over the selection, or, for a caret on the FIRST
    ///   item of its list, `ShiftListIndent { delta: 1 }` (the whole list
    ///   moves); Shift+Tab → `ChangeListLevel { delta: -1 }`. Inside a
    ///   table cell too (an item with no level and no step to give back,
    ///   issue #1250, leaves Shift+Tab to the table: the previous cell);
    /// - otherwise, caret in a table cell → `MoveCaret { NextCell |
    ///   PrevCell }` (Tab past the last cell appends a row);
    /// - otherwise, caret in a list item: Tab → `InsertText "\t"` (Word
    ///   inserts a tab character inside an item's text, also after a
    ///   Shift+Enter line break), Shift+Tab → `ChangeListLevel { delta:
    ///   -1 }`;
    /// - otherwise, a selection over several paragraphs, or over one whole
    ///   one: `FormatSelection { IndentMore | IndentLess }` (issue #1109:
    ///   the paragraphs move, their text stays);
    /// - otherwise Tab → `InsertText "\t"` at the caret (replacing the part
    ///   of one paragraph that is selected); Shift+Tab does nothing and
    ///   answers the selection.
    ///
    /// Replies what the resolved command replies.
    TabKey {
        shift: bool,
    },

    /// Issue #658 — query the paragraph styles a style menu lists, in
    /// order: the document's own (quick styles first by `w:uiPriority`,
    /// hidden ones left out, display names in Word's spelling) plus the
    /// latent Word built-ins it does not define (`engine::style_gallery`).
    /// A pure read; replies `Event::StyleGallery`.
    GetStyleGallery,
    /// Issue #600 — Insert Table at the ENGINE's live caret (the toolbar's
    /// command; [`Command::InsertTable`] stays the explicit block-position
    /// form). The shell used to compute a block position from its mirror
    /// of the last `SelectionChanged`, which lags the queue (a click then
    /// the toolbar inserted at the previous caret), and could not express
    /// Word's placement, which depends on the caret OFFSET:
    /// - inside a paragraph's text: the paragraph is split and the table
    ///   goes between the halves;
    /// - at the start of a paragraph with text: above it;
    /// - at its end (an empty paragraph included): below it.
    ///
    /// In a table cell the table nests there (#563). The new table spans
    /// the text area at the caret (#754), its cells type in the insertion
    /// point's character formatting (#771), and a right-to-left insertion
    /// paragraph gives a right-to-left table (`<w:bidiVisual/>`, #779).
    /// The caret moves to the start of the first cell. Replies
    /// `SelectionChanged`; no caret, or dimensions past Word's caps, is a
    /// typed `Event::Error`.
    InsertTableAtCaret {
        rows: u32,
        cols: u32,
    },

    /// Issue #864 — what the Table Properties dialog and the table menus
    /// show: the innermost table the selection is in, with the values the
    /// selected rows, columns and cells share. Read-only; the engine owns
    /// the selection, so nothing is passed. Replies
    /// `Event::TableProperties` (no table: `table` absent).
    GetTableProperties,
    /// Issue #864 — give the table at `table_path` the table style
    /// `style_id` (absent: "Clear", no style). A built-in style of Word's
    /// the document lacks is defined in it on first use. Only
    /// `<w:tblStyle>` changes: the style options and what the cells set
    /// themselves stay.
    ApplyTableStyle {
        table_path: BlockPath,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        style_id: Option<String>,
    },
    /// Issue #864 — the tiles of the table style gallery, the built-in ones
    /// in `accent` (`0` neutral, `1`–`6` the theme's accents; absent: the
    /// accent of the current table's style), drawn with the style options of
    /// the table the selection is in. Answered by
    /// [`crate::Event::TableStyleGallery`].
    GetTableStyleGallery {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        accent: Option<u8>,
    },
    /// Issue #864 — make rows / grid columns `from ..= to` equally high /
    /// wide; they keep the height / width they have together.
    DistributeTable {
        table_path: BlockPath,
        axis: TableAxis,
        from: u32,
        to: u32,
        /// The laid-out sizes of every row / column in twips. The shell
        /// leaves it empty and the engine measures; the crash-recovery
        /// journal records what was measured (a replay has no layout).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        measured: Vec<i32>,
    },
    /// Issue #864 / #46 — Word's AutoFit behaviours.
    AutoFitTable {
        table_path: BlockPath,
        mode: TableAutoFit,
        /// The laid-out column widths in twips (see
        /// [`Command::DistributeTable`]).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        measured: Vec<i32>,
    },
    /// Issue #864 — sort rows `from ..= to` by up to three columns. Refused
    /// for a table with vertically merged cells. `header`: the first of
    /// those rows is a heading and stays where it is; rows that repeat as
    /// header rows always do.
    SortTable {
        table_path: BlockPath,
        from: u32,
        to: u32,
        keys: Vec<TableSortKey>,
        header: bool,
    },
    /// Issue #801 — put text in a CHARACTER style (`<w:rStyle>`), or, with
    /// `style_id: None`, in none (the document's default one). Character
    /// formatting like [`Command::ApplyFormatting`] in every respect:
    /// `range: None` is the engine's live selection, the same characters
    /// and paragraph marks are covered (cells, a rectangle of cells, every
    /// story), a caret arms the style for the text typed next, review mode
    /// records it, and the text's direct formatting stays (Word).
    ///
    /// `style_id` is an id of `Event::StyleGallery.character_styles`; a
    /// Word built-in the document does not define is materialized from
    /// Word's definition. An id that names no character style is a typed
    /// `Event::Error` (`NoSuchTarget`).
    ApplyCharacterStyle {
        range: Option<LogicalRange>,
        style_id: Option<String>,
    },
    /// Issue #847 — Word's three ways back to plain formatting, on the
    /// engine's LIVE selection: Clear All Formatting (the toolbar), Ctrl+Space
    /// (characters) and Ctrl+Q (paragraphs). The rules (what goes, what
    /// stays, when a paragraph is included) are `engine::ClearScope`'s. A
    /// bare caret (issue #905): `Paragraph` resets its paragraph, `All`
    /// also clears the word it touches, `Character` changes no text; behind
    /// `All` and `Character` the next text typed is plain. One undo step;
    /// nothing changed, none.
    /// Replies `SelectionChanged`; no selection is a typed `Event::Error`.
    ClearFormatting {
        scope: ClearFormattingScope,
    },
    /// Issue #847 — the Format Painter's pick-up (Ctrl+Alt+C): remember the
    /// formatting of the live selection, or of a bare caret's paragraph and
    /// the text typed there (`engine::CopiedFormat`). Changes no document.
    /// Kept by the engine (logged, and in every snapshot, so a recovery
    /// still has it) until the next one or a new document. Replies
    /// `SelectionChanged`.
    CopyFormatting,
    /// Issue #847 — paint the copied formatting onto the live selection
    /// (the painter's drop, Ctrl+Alt+V); a bare caret paints the word it
    /// stands in or touches, and its paragraph when one was copied. One
    /// undo step; nothing copied, or nothing changed: none. Replies
    /// `SelectionChanged`.
    PasteFormatting,
    /// Issue #847 — Change Case on the live selection, or on the word a bare
    /// caret stands in (`engine::LetterCase`). One undo step; formatting,
    /// links and comments follow their letters, and review mode records a
    /// replacement. Replies `SelectionChanged`.
    ChangeCase {
        to: LetterCaseChange,
    },
    /// Issue #848 — what a formatting key does to the engine's LIVE
    /// selection (body, story, cell rectangle): one command per key, so a
    /// key pressed right after typing never acts on the shell's lagging
    /// mirror. One undo step; nothing changed, none. A bare caret's size
    /// step arms the next text typed. Replies `SelectionChanged`.
    FormatSelection {
        op: SelectionFormat,
    },

    /// Issue #866 — mark the live selection as the bookmark `name`; a caret
    /// marks the place it stands at. A bookmark of that name moves here. The
    /// selection stays; one undo step. Refused with `InvalidArgument` for a
    /// name Word does not take: it starts with a letter and holds letters,
    /// digits and underscores, 40 characters at most.
    AddBookmark {
        name: String,
    },
    /// Issue #866 — delete the bookmark `name`; the text it marks stays.
    DeleteBookmark {
        name: String,
    },

    /// Issue #866 — what a caption made now would caption, and the labels
    /// in use with the number each takes there. A pure read; replies
    /// [`crate::Event::CaptionContext`].
    GetCaptionContext {
        /// Beside the picture at this place instead of what is selected.
        #[serde(default)]
        picture: Option<LogicalPos>,
        /// Issue #1035 — count in chapters that begin with a heading of this
        /// level, 1 to 9: the reply says the chapter's number too.
        #[serde(default)]
        chapter: Option<u8>,
    },
    /// Issue #866 — Word's Insert Caption: a paragraph in the `Caption`
    /// style with the label, its next number (a `SEQ` field) and `text`,
    /// above or below the picture, the table the caret is in, or the caret's
    /// paragraph (an empty one becomes the caption). The captions behind it
    /// are renumbered in the same undo step; the caret moves to its end.
    /// Body only.
    InsertCaption {
        label: String,
        text: String,
        number: CaptionNumber,
        above: bool,
        /// Write the number without the label.
        without_label: bool,
        #[serde(default)]
        picture: Option<LogicalPos>,
        /// Issue #1035 — count in its chapter: "2-1".
        #[serde(default)]
        chapter: Option<CaptionChapter>,
    },
    /// Issue #866 — a table of figures at the caret: a `TOC` field that
    /// lists the captions of one label with their pages (Word's
    /// `TOC \h \z \c "Figure"`). Placed and refused like
    /// [`Self::InsertToc`], and rebuilt by `UpdateFields` with it.
    InsertTableOfFigures {
        label: String,
        /// `false` lists the texts alone, without label and number.
        with_number: bool,
    },

    /// Issue #866 — what a cross-reference can name: the numbered items,
    /// headings, captions and notes of the body, in document order (the
    /// bookmarks are in [`Self::GetDocumentOutline`]). A pure read; replies
    /// [`crate::Event::ReferenceTargets`].
    GetReferenceTargets,
    /// Issue #866 — Word's Insert Cross-reference over the live selection,
    /// in any story: a `REF`, `PAGEREF` or `NOTEREF` field that repeats
    /// `content` of the bookmark `bookmark`, or of the target at `at`
    /// ([`crate::ReferenceTarget::at`]), which gets a hidden `_Ref…` bookmark
    /// when it has none. One undo step. `OutOfRange` when the target is not
    /// there, or has no such content. `UpdateFields` brings it up to date.
    InsertReference {
        #[serde(default)]
        bookmark: Option<String>,
        #[serde(default)]
        at: Option<LogicalPos>,
        content: ReferenceContent,
        /// A click on it goes to the target, in Word too (`\h`).
        link: bool,
    },

    /// Issue #850 — Go to page: put the caret at the start of page `page`'s
    /// first body line. `page` is the 1-based PHYSICAL page, the number
    /// the status bar counts ("Page 3 of 12"), not the formatted number a
    /// restarted section prints.
    ///
    /// A page the viewport cull has not laid out yet is laid out first
    /// (the engine's one lazy expansion routine). An open header / footer,
    /// note or text box is left, exactly as a click in the body does. A
    /// page the document does not have answers `Event::Error { kind:
    /// OutOfRange }` naming the page count and changes nothing. Replies
    /// `SelectionChanged` (revealed).
    GoToPage {
        page: u32,
    },

    /// Issues #850 / #846 — the document's outline: every heading of the
    /// body in document order (path, level, text, number) and every
    /// bookmark a list shows. The one query behind the navigation pane and
    /// the link dialog's "Headings and Bookmarks" tab. A pure read; replies
    /// [`crate::Event::DocumentOutline`].
    GetDocumentOutline,

    /// Issue #845 — the live selection as text for the search box: a short
    /// stretch of one paragraph that a search finds again. A pure read;
    /// replies [`crate::Event::FindSeed`].
    GetFindSeed,

    /// Issue #845 — search the whole document (table cells, text boxes,
    /// headers and footers, footnotes and endnotes): how many matches
    /// `query` has, which one is selected, and `rows` rows of the results
    /// list from `first_row` on (at most 500 in one reply; the count is
    /// always exact). A pure read of the model, so it is complete before the
    /// document is laid out. Replies [`crate::Event::FindResults`]; ask
    /// again when `SelectionChanged.document_revision` moves.
    Find {
        query: FindQuery,
        first_row: u32,
        rows: u32,
    },

    /// Issue #845 — where the matches on the pages `first_page` ..=
    /// `last_page` (0-based) stand. Reads those pages only, so it costs
    /// nothing extra on a long document. A page past the laid-out ones has
    /// none yet. Replies [`crate::Event::FindHighlights`].
    GetFindHighlights {
        query: FindQuery,
        first_page: u32,
        last_page: u32,
    },

    /// Issue #845 — select one match and reveal it: past the laid-out pages,
    /// in a table cell, or in another story, which is then the one being
    /// edited (`SelectionChanged.editing_story`; a match in the body leaves
    /// a header). Replies `SelectionChanged`, with the selection where it
    /// was when there is no match to go to.
    GoToMatch {
        query: FindQuery,
        to: MatchTarget,
    },

    /// Issue #845 — replace the current match: the one `GoToMatch` went to,
    /// for as long as its selection stands (issue #1040), else the one the
    /// selection covers. The caret is then behind the new text, so
    /// `GoToMatch { to: Next }` goes on from it. Changes nothing when the
    /// selection is no match. The new text takes the formatting of the first
    /// character it replaces and, unless `query.match_case`, its capitals;
    /// review mode records it. One undo step of its own. Replies
    /// `SelectionChanged` with `replaced`.
    ReplaceMatch {
        query: FindQuery,
        replacement: String,
    },

    /// Issue #845 — replace every match, in every story, as ONE undo step.
    /// A match the document's protection does not let the user change is
    /// left alone and counted. Replies `SelectionChanged` with `replaced`.
    ReplaceAllMatches {
        query: FindQuery,
        replacement: String,
    },
    /// Issue #846 — make the live selection a link, or change the link the
    /// caret touches or the selection lies in (its text keeps the formatting
    /// it had). With a collapsed caret outside a link a new one is inserted
    /// there. The caret goes to the link's end; one undo step. Refused with
    /// `InvalidArgument` for an address no editor may open.
    SetLink {
        /// Where the link goes; absent keeps the edited link's address (only
        /// the text changes).
        #[serde(default)]
        #[tsify(optional)]
        target: Option<LinkAddress>,
        /// The text it shows; absent (or empty) keeps the text there is, and
        /// a new link at the caret shows its address, a heading its text.
        #[serde(default)]
        #[tsify(optional)]
        text: Option<String>,
    },
    /// Issue #846 — the link the caret touches, or every link the selection
    /// reaches, becomes plain text; the text stays.
    RemoveLink,
    /// Issue #846 — what [`Command::SetLink`] would act on, for the link
    /// dialog. A pure read; replies [`crate::Event::LinkContext`].
    GetLinkContext,
    /// Issue #149 — the link under a point of page `page` (page-local device
    /// px), in the story a click there would reach, without moving the caret.
    /// A pure read; replies [`crate::Event::LinkTarget`].
    ResolveLinkAtPoint {
        page: u32,
        at: Point,
    },
    /// Issues #149 / #850 / #866 — put the caret at a place of the document,
    /// in whatever story it is, and reveal it: a followed link, an entry of
    /// the navigation pane, the Bookmark dialog. Lays the document out as far
    /// as needed. A place that is gone is `NoSuchTarget`; one no page shows
    /// (an unused header) or the caret cannot be put in is
    /// `UnsupportedHere`. Nothing has moved then.
    GoToPlace {
        place: DocumentPlace,
        /// Select what the bookmark covers, as Word's Go To does; the caret
        /// is the end it starts at.
        #[serde(default)]
        select: bool,
    },
    /// Issue #860 — the colour of every page (`<w:background w:color>` with
    /// `<w:displayBackgroundShape/>`); absent takes it away. One undo step,
    /// none when the pages already look like that. Never tracked, as in
    /// Word. Replies `SelectionChanged` (`page_marks`).
    SetPageColor {
        color: Option<Color>,
        /// Issue #938 — a colour of the document's theme instead: the engine
        /// knows its value, and the file refers to the theme.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        theme: Option<ThemeColor>,
    },
    /// Issue #860 — the text watermark of every section, as Word writes it:
    /// a shape in each header the pages use (a section without one gets an
    /// empty header for it; the text of a header stays). It replaces the
    /// watermark there is; absent only takes that away. Replies
    /// `SelectionChanged` (`page_marks`).
    SetWatermark {
        watermark: Option<BridgeWatermark>,
    },
    /// Issue #860 — Word's horizontal line (full width, 1.5 pt, grey) at
    /// the caret, in place of the selection. The caret stands after it.
    InsertHorizontalLine,
    /// Issues #1024 / #903 — select the picture, shape or line a
    /// [`crate::ImageRect`] lists, as an object
    /// ([`crate::SelectionKind::Object`]); the four fields are the rect's own.
    /// `NoSuchTarget`, and nothing changes, when no such object stands there
    /// or another story is being edited.
    SelectObject {
        path: BlockPath,
        at: u32,
        /// The story `path` is rooted in; absent for the body.
        #[serde(default)]
        #[tsify(optional)]
        story_area: Option<HeaderFooterArea>,
        #[serde(default)]
        story_rid: String,
    },
    /// Issues #47 / #67 — how the page shows tracked changes. A view: the
    /// document, its history and its file stay as they are, and every
    /// position on the wire keeps addressing the document, not the page.
    /// Replies `SelectionChanged` (`markup_view`).
    SetMarkupView {
        view: MarkupView,
    },
    /// Selects a tracked change and goes to it, into a header, a note, a
    /// text box or a cell if it is there. A view that hides the changes
    /// gives way to All Markup. Without a change nothing moves.
    GoToChange {
        to: ChangeTarget,
    },
    /// Accepts (or rejects) the tracked changes the selection touches, of a
    /// longer change only the part it covers; with a caret, the change it
    /// stands in. One undo step, none where it touches no change. "Accept
    /// and move to next" is this and then [`Command::GoToChange`].
    ResolveSelectedChanges {
        accept: bool,
        /// These records instead, by `revision_id`, wherever they are: a
        /// card of the review pane, and what the journal keeps of a decision
        /// about the change `GoToChange` had gone to. A typed error when none
        /// of them is there any more.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        changes: Option<Vec<u32>>,
    },
    /// Issue #871 — Word's `Ctrl+Shift+Enter`, Layout > Breaks > Column: a
    /// column break (U+000E, saved as `<w:br w:type="column"/>`) at the
    /// caret, in place of the selection. The text behind it goes on at the
    /// top of the next column (the next page from the last one), in the same
    /// paragraph; in a header or footer (issue #1302) in the next line. With
    /// the selection in a table it is [`Command::SplitTable`], as that key is
    /// in Word (issue #1356).
    InsertColumnBreak,
    /// Issue #1050 — Word's Insert > Page Numbers: the number of the page in
    /// a line of its own at the top of the header (footer), in every section
    /// that shows this kind of page. It replaces the number that band has;
    /// the same number again changes nothing. One undo step, recorded in
    /// review mode (issue #1054). The caret stays where it is, unless that
    /// header is being edited: then it stands behind the number.
    InsertPageNumbers {
        /// `Header` or `Footer`; anything else is an `InvalidArgument`.
        area: HeaderFooterArea,
        /// Left and right are those of the page, in every direction of text.
        place: PageNumberPlace,
        /// "3 of 12".
        with_count: bool,
        /// The kind of page. Absent: the one the caret stands on, which the
        /// journal fills in (a replay lays nothing out).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        role: Option<crate::BridgeHfRole>,
    },
    /// Issue #1050 — take the page numbers out of every header and footer,
    /// with the words that only go with them. One undo step, none when there
    /// are none.
    RemovePageNumbers,
    /// Issue #1050 — how the pages of the caret's section (that of the story
    /// being edited) are counted (`<w:pgNumType>`): the format, a `w:fmt`
    /// value such as `lowerRoman`, and the number of the first page. Absent:
    /// the count goes on from the section in front. Replies
    /// `SelectionChanged` (`section_geometry`).
    SetPageNumbering {
        format: String,
        start_at: Option<u32>,
        /// Issue #1194 — the number of the page's chapter in front of its own:
        /// "2-14". Absent: the page's alone.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        chapter: Option<CaptionChapter>,
    },
    /// Issue #853 — crop, turn and mirror the picture anchored at `(path,
    /// at)`, addressed as [`Command::ResizeImage`] does. `size` and `offset`
    /// go along because a crop makes the frame smaller by what it cuts, and
    /// what is left of a floating picture stays where it is: one crop, one
    /// resize by a corner, one dialog is one command and one undo step (none
    /// when nothing changes). A shape, a line and a group are turned and
    /// mirrored by it too (issue #1099, [`ImageRect::can_turn`]); only a
    /// picture is cropped. Refused with `OutOfRange` for a value no document
    /// may hold and for a crop that leaves nothing of the picture, with
    /// `NoSuchTarget` where nothing stands that has such a framing to set.
    SetImageFraming {
        path: BlockPath,
        at: u32,
        framing: PictureFraming,
        /// The frame's new size; absent = as it is.
        #[serde(default)]
        #[tsify(optional)]
        size: Option<PictureSize>,
        /// A floating picture's new place; absent = as it is.
        #[serde(default)]
        #[tsify(optional)]
        offset: Option<PictureOffset>,
        /// The story `path` is rooted in (`ImageRect.story`).
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #853 — what the picture tools need to know about one picture
    /// before they open: its natural size and, with `data`, its file (the
    /// crop mode shows the part that is cut away, which no canvas has). A
    /// pure read; replies [`crate::Event::PictureDetails`].
    GetPictureDetails {
        path: BlockPath,
        at: u32,
        #[serde(default)]
        data: bool,
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #896 — what somebody who cannot see the object anchored at
    /// `(path, at)` is told about it: `text` replaces its description (blank
    /// = none), `decorative` marks it as one a screen reader passes over
    /// (left out where the markup has no room for the mark,
    /// `PictureDetails.decorative`). One undo step, none when it says so
    /// already. Refused with `NoSuchTarget` where nothing that can be
    /// described stands: a picture, a shape and a chart can.
    SetImageAltText {
        path: BlockPath,
        at: u32,
        text: String,
        #[serde(default)]
        decorative: bool,
        /// The story `path` is rooted in (`ImageRect.story`).
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #898 — Word's Insert > Equation. `linear` is the equation in
    /// UnicodeMath, the linear form of Word (Unicode Technical Note #28), built
    /// up at once: `(a+b)/c`, `\sqrt(x)`; `⬚` is an argument still to be
    /// written; empty = an equation to type into. It takes the place of the
    /// selection, on a line of its own when its paragraph holds nothing else,
    /// and the caret stands in it. With the caret already in an equation
    /// ([`crate::SelectionKind::Equation`]) `linear` goes in there, around the
    /// selected part of it; `replace` puts it in the place of everything the
    /// equation says. One undo step, recorded in review mode.
    InsertEquation {
        #[serde(default)]
        linear: String,
        #[serde(default)]
        replace: bool,
    },
    /// Issue #898 — the equation the selection is in (or covers) in the text
    /// or on a line of its own, there at the left, in the middle or at the
    /// right. One undo step, none when it stands so already.
    SetEquationLayout {
        display: bool,
        #[serde(default)]
        align: crate::EquationAlign,
    },
    /// Issue #1064 — Word's "Delete Rows" / "Delete Columns": every row (grid
    /// column) of the innermost table the selection touches goes, in one
    /// undo step; the engine knows the selection, so nothing is passed. With
    /// only the caret in a merged cell that is the first row (column) it
    /// spans. A merged cell that runs on below the rows stays with its
    /// content, and with no row left the table goes. The caret goes to the
    /// row (column) that took their place. In review mode the rows are
    /// recorded as deleted; columns cannot be recorded yet and are refused
    /// (`ErrorKind::CannotTrackChange`). Outside a table: `NoSuchTarget`.
    DeleteTableSelection {
        axis: TableAxis,
    },
    /// Issue #921 — Word's Sort for text: the paragraphs the live selection
    /// reaches change places, ordered as [`Command::SortTable`] orders rows,
    /// by the whole paragraph or by a field of it. `header` keeps the first
    /// one where it is. One undo step, none when they are in order. Refused
    /// with `UnsupportedHere` when a table, a section break or a field over
    /// several paragraphs is among them, and in review mode
    /// (`CannotTrackChange`).
    SortParagraphs {
        keys: Vec<ParagraphSortKey>,
        separator: TextSeparator,
        header: bool,
    },
    /// Issues #920 / #921 — how many paragraphs the live selection reaches
    /// and how many fields they have, for the dialogs that ask by which. A
    /// pure read; replies [`crate::Event::TextFields`].
    GetTextFields {
        /// Count the fields between this character too.
        #[serde(default)]
        #[tsify(optional)]
        other: Option<char>,
    },
    /// Issue #133 — from the footnote or endnote reference at the caret into
    /// its note, and from a note back behind its reference; the view follows.
    /// Answers `SelectionChanged`; anywhere else nothing moves.
    GoToNote,
    /// Issue #167 — Escape: one step outwards. From an equation to the text
    /// behind it; from the text of a text box to the box as an object
    /// ([`crate::SelectionKind::Object`], in the story it stands in); from a
    /// selected object to the caret in front of it; from a header or footer
    /// to the body; from a note behind its reference, the view with it. In
    /// the body's text nothing happens. The engine says which: its selection
    /// is the live one.
    StepOut,
    /// Issue #167 — the way back in: a selected text box gives its text the
    /// caret, at the end. Nothing happens when none is selected.
    StepIn,
    /// Issue #938 — the theme colours a palette offers for this document. A
    /// pure read; replies `Event::ThemeColors`.
    GetThemeColors,
    /// Issue #938 — give the selected text (or, with only a caret, what is
    /// typed next) a colour of the document's theme. What `ApplyFormatting`
    /// does with a colour, but the file refers to the theme.
    SetTextThemeColor {
        color: ThemeColor,
    },
    /// Issue #1180 — replace the text of the comment or reply `id`: a line
    /// of `text` is a paragraph of it. Its author, its date, its place in
    /// the text and its thread stay. One undo step, none when it says that
    /// already; an id that names no comment is `NoSuchTarget`. Admitted
    /// where comments are, also while a header, a note or a text box is
    /// open: it names its comment and touches no text of the story.
    EditComment {
        id: u32,
        text: String,
    },
    /// Issue #1214 — what the paragraphs the live selection reaches show of
    /// their settings, for the Paragraph dialog. A pure read; replies
    /// [`crate::Event::ParagraphProperties`].
    GetParagraphProperties,
    /// Issue #1214 — change those settings: what the patch names and nothing
    /// else, where a paragraph does not show it already. One undo step for
    /// all of it, none when nothing changes; recorded in review mode.
    SetParagraphProperties {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        patch: ParagraphPropertiesPatch,
    },
    /// Issue #1215 — divide words at the ends of the lines, in the whole
    /// document (`<w:autoHyphenation/>`), or not. One undo step, none when it
    /// is so already. Never tracked, as in Word. Replies `SelectionChanged`
    /// (`auto_hyphenation`).
    SetAutoHyphenation {
        on: bool,
    },
    /// Issue #445 — Word's "Encrypt with Password": the next save writes the
    /// file with this password, with none (or an empty one) a file everybody
    /// can read. The document has unsaved changes until then; no undo step.
    /// Replies [`crate::Event::DocumentPassword`]; `OutOfRange` for one that
    /// is too long.
    SetDocumentPassword {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        password: Option<Password>,
        /// A password was given and is not told here: what the journal keeps
        /// of this command. The engine knows from it that the file must not
        /// be written without one ([`crate::FilePasswordState::Forgotten`]).
        #[serde(default)]
        #[tsify(optional)]
        withheld: bool,
    },
    /// Issue #934 — put a picture behind every page, in place of the
    /// watermark there is (`SetWatermark` takes it away again). One undo
    /// step, none for the picture that is there already. Replies
    /// [`crate::Event::SelectionChanged`], `page_marks` with it.
    SetPictureWatermark {
        /// Absent (issue #1347): the picture that is there, for another size
        /// or colour; `InvalidArgument` when there is none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        image: Option<ImageBlob>,
        /// How large it stands, 1 being its own size (0.01 to 10); absent: as
        /// large as the page's margins allow.
        #[serde(default)]
        #[tsify(optional)]
        scale: Option<f32>,
        /// Pale, so that the text on it can be read.
        washout: bool,
    },
    /// Issues #1221 / #1223 — give the list of every selected item the format
    /// `format`: a marker for the level of the outermost selected item, or
    /// markers for all levels. A bare caret changes the whole list, a
    /// selection its items alone, which leave for a list of their own; no
    /// other list changes, one over the same definition included. These items
    /// and a paragraph in no list join the neighbouring list that shows this
    /// format already, else a new one ([`Command::ToggleList`]'s rule). One
    /// undo step, none when all of it is so already. Refused with
    /// `InvalidArgument`: an unknown number format, a marker that is empty or
    /// longer than Word's 31 characters, a `%1` in the text around the number.
    SetListFormat {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        range: Option<LogicalRange>,
        format: ListFormat,
    },
    /// Issue #1221 — the format of the list the caret is in, for the menus
    /// that offer them. A pure read; replies [`crate::Event::Numbering`].
    GetNumbering,
    /// Issue #1224 — number the headings, `1`, `1.1`, `1.1.1`, or take their
    /// numbers off (`numbers` absent). The heading STYLES get them, so every
    /// heading has its own, one made later too, and a change is no tracked
    /// one, as with [`Command::ModifyStyle`]. One undo step, none when it is so
    /// already. A word longer than Word's level text, or with a `%1` in it, is
    /// refused with `InvalidArgument`.
    SetHeadingNumbers {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        numbers: Option<HeadingNumbers>,
    },
    /// Issue #1261 — the formatting marks (a dot in every space, the end of a
    /// paragraph, the name of a break) on the pages of the screen or off
    /// them. They are paint: no letter moves, and nothing of it is in the
    /// document, its file or an export. The shell tells every engine anew.
    /// Answers `SelectionChanged`.
    SetFormattingMarks {
        enabled: bool,
        /// What the page calls the breaks, in the language of the shell.
        #[serde(default)]
        names: FormattingMarkNames,
        /// Issue #910 — hidden text shows without the marks too, with a dotted
        /// line under it; with them it always does, as in Word. It is laid out
        /// and edited like all other text, and printed, exported and copied as
        /// if it were off.
        #[serde(default)]
        hidden_text: bool,
    },
    /// Issue #920 — Word's Convert Text to Table: the paragraphs the live
    /// selection reaches become the table Insert Table makes, with `columns`
    /// columns. The fields of a paragraph, cut at `separator`, are the cells of
    /// a row; short ones are filled up, what is too long goes on in the next
    /// row; with `PARAGRAPH` the paragraphs themselves fill the cells row by
    /// row. The separators go, everything else stays with its text, and the
    /// table is selected. One undo step. Refused with `UnsupportedHere` when a
    /// table, a section break, a field over several paragraphs, a tracked
    /// paragraph mark or a part of a content control is among them,
    /// `OutOfRange` when the table would be too large or nested too deep, and
    /// in review mode (`CannotTrackChange`).
    ConvertTextToTable {
        separator: TextSeparator,
        columns: u32,
    },
    /// Issue #920 — the way back: the rows the live selection touches, or the
    /// whole table with only the caret in it, become paragraphs, a row's cells
    /// with `separator` between them. The other rows stay a table, and so does
    /// a table in a cell. The text is selected. One undo step. Refused with
    /// `NoSuchTarget` outside a table, `UnsupportedHere` when rows are tracked
    /// changes or a content control would be cut, and in review mode.
    ConvertTableToText {
        separator: TextSeparator,
    },
    /// Issue #1304 — paint the shape or the text box anchored at `(path, at)`:
    /// its area, its outline, the space between its edge and its text, and
    /// (#1254) whether it is as high as its text. What `look` leaves out stays
    /// as the file has it. One undo step, none when it looks like that
    /// already. Refused with `UnsupportedHere` for a group and for what the
    /// shape has no place for (a line has no area), with `NoSuchTarget` where
    /// no shape stands. [`crate::ImageRect::look`] reads it back.
    SetShapeLook {
        path: BlockPath,
        at: u32,
        look: ShapeLookPatch,
        /// The story `path` is rooted in (`ImageRect.story`).
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #1305 — Insert > Shapes: a new shape in Word's look (the theme's
    /// first accent), in front of the text, held by the paragraph at `at`; the
    /// caret's when absent, behind what is selected. It is selected then:
    /// `SetShapeLook`, `SetImageWrap`, `ResizeImage` … take over, and Enter
    /// (`SplitParagraph` without a place) gives it a text, all but a line. In
    /// the body, a table cell, a header or a footer; refused with `InStory` in
    /// a note and in a text box, with `InTableCell` in a table inside a table.
    InsertShape {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        at: Option<LogicalPos>,
        shape: ShapePreset,
        width_emu: i64,
        height_emu: i64,
    },
    /// Issue #1298 — a style of the user's own, made from the formatting of
    /// the engine's LIVE selection (a bare caret: its paragraph) and put on it:
    /// the text looks as before and has that formatting from the style. One
    /// undo step; review mode records the change of the text. Replies
    /// [`crate::Event::SelectionChanged`]; `StyleNameInvalid` or
    /// `StyleNameTaken` for a name it cannot have, `NoSuchTarget` when
    /// `based_on` or `next` names no style.
    NewStyle {
        name: String,
        kind: StyleKind,
        /// An id of [`crate::Event::StyleGallery`]; absent: the style the text
        /// is in.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        based_on: Option<String>,
        /// The style of the paragraph Enter makes after one in this style;
        /// absent: the style itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        next: Option<String>,
    },
    /// Issue #1299 — "Update <style> to match selection": the paragraph or
    /// character style `style_id` takes the look of the live selection, all
    /// text in it follows, and the selection is put into it. One undo step,
    /// none when it matches already. Replies
    /// [`crate::Event::SelectionChanged`]; `NoSuchTarget` for an unknown id.
    UpdateStyle {
        style_id: String,
    },
    /// Issue #1077 — Word's Breaks > Text Wrapping: the line break of
    /// Shift+Enter, saved as `<w:br w:type="textWrapping" w:clear="all"/>`.
    /// The text behind it goes on below the pictures and shapes beside the
    /// line, or on the next line where nothing stands beside it. Goes wherever
    /// text does, table cells and headers too, and replaces what is selected.
    InsertTextWrappingBreak,
    /// Issue #447 — Word's "Stop Protection": the document may be edited
    /// again, and a save writes it without `<w:documentProtection>`. No undo
    /// step. Replies [`crate::Event::SelectionChanged`]. `WrongPassword` when
    /// the protection has a password and this is not it (or none is given),
    /// `UnsupportedHere` when the file does not say in a way that can be
    /// checked what it is.
    StopProtection {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        password: Option<Password>,
        /// The password was right and is not told here: what the journal
        /// keeps of this command. Believed only while a recovery replays the
        /// journal.
        #[serde(default)]
        #[tsify(optional)]
        proven: bool,
    },
    /// Issue #1343 — Word's "Restrict Editing": from now on the document takes
    /// only what `mode` allows, here and in the saved file. With a password
    /// it takes the password to end it. No undo step, and the history ends
    /// here: Undo would change a document that is not to be changed. Replies
    /// [`crate::Event::SelectionChanged`]; refused while the document is
    /// protected already.
    ProtectDocument {
        mode: ProtectionMode,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        password: Option<Password>,
        /// What became of a password that is not told here: what the journal
        /// keeps of this command.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        seal: Option<ProtectionSeal>,
        /// There was a password, and nobody can say what became of it: the
        /// command does nothing, or anybody could end the protection.
        #[serde(default)]
        #[tsify(optional)]
        withheld: bool,
    },
    /// Issue #947 — what the chart anchored at `(path, at)` shows: its kind,
    /// title, legend, categories and numbers. A pure read; replies
    /// [`crate::Event::ChartData`].
    GetChart {
        path: BlockPath,
        at: u32,
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #947 — that chart shows `data` now, and the workbook the document
    /// holds for it says the same. What `data` does not name (colours, fonts,
    /// axes) stays. One undo step, none when it says so already. Refused with
    /// `UnsupportedHere` for a chart whose numbers cannot be changed
    /// ([`crate::Event::ChartData`] says so before), with `OutOfRange` for
    /// more than a chart holds.
    SetChart {
        path: BlockPath,
        at: u32,
        data: ChartData,
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #1339 — number the footnotes, or the endnotes, of the sections
    /// the live selection touches (the one an open note belongs to), or of the
    /// whole document. One undo step, none when they are numbered so already.
    /// Answers `SelectionChanged`. Refused with `InvalidArgument`: an unknown
    /// number format, endnotes counted by the page; with `OutOfRange`: a first
    /// number that is none of 1 to 16383.
    SetNoteNumbering {
        endnotes: bool,
        numbering: NoteNumbering,
        whole_document: bool,
    },
    /// Issue #1322 — whether the engine says what the caret meets (letters,
    /// words, lines, what was selected, headings, cells, links, tracked
    /// changes) in [`crate::Event::Announcement`]s with `spoken` parts, one
    /// per command. Off until it is sent, again after a recovery: a choice of
    /// this browser, no part of the document. Replies
    /// [`crate::Event::SelectionChanged`].
    SetCaretReading {
        on: bool,
        /// Forward, the letter or word the caret went over is said, as
        /// VoiceOver does on a Mac; absent: the one it stands in front of
        /// now, as every screen reader on Windows and Linux does.
        #[serde(default)]
        #[tsify(optional)]
        passed: bool,
    },
    /// Issue #947 — Insert > Chart: a new chart that shows `data`, in the line
    /// of the engine's caret, in place of what is selected, with a workbook in
    /// the document that says the same. A column chart where `data` names no
    /// kind. In every story a picture goes into; one undo step; recorded in
    /// review mode. It is selected then: `SetChart`, `ResizeImage` … take
    /// over. Refused with `OutOfRange` for more than a chart holds.
    InsertChart {
        data: ChartData,
    },
    /// Issue #1175 — the tables on page `page` (0-based) of the text that is
    /// being edited, for the pointer: its lines and its rows and columns.
    /// Answers [`crate::Event::TableFrames`].
    GetTableFrames {
        page: u32,
    },
    /// Issue #1175 — a line of the table at `table_path` was dragged by `by`
    /// twips, in reading direction or down. A line between two columns gives
    /// one what it takes from the other, the last one makes the last column
    /// and the table wider or narrower, the line under a row makes the row
    /// higher or lower. No column gets narrower than its longest word (in a
    /// fixed table: than a letter needs), no row lower than its text. One undo
    /// step, none when nothing moves. `measured`: what the engine read off the
    /// page (the columns' widths, or the row's height, in twips); only its own
    /// journal fills it.
    MoveTableLine {
        table_path: BlockPath,
        line: TableLine,
        by: i32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        #[tsify(optional)]
        measured: Vec<i32>,
    },
    /// Issue #1175 — the rows or columns `from` to `to` of the table at
    /// `table_path`, picked beside it with the pointer, are the selection:
    /// whole cells, whatever is merged into them included. Either end may be
    /// the greater one, and one past the table's last is the last. All rows
    /// are the whole table. Replies [`crate::Event::SelectionChanged`].
    SelectTableLines {
        table_path: BlockPath,
        axis: crate::TableAxis,
        from: u32,
        to: u32,
    },
    /// Issue #1345 — several patches for the selected text (or for what is
    /// typed next), the later one laid over the earlier, as ONE change: one
    /// undo step. The Font dialog gives Latin text and complex scripts values
    /// of their own ([`TextAttrsPatch::font_slot`]). In every other respect
    /// [`Command::ApplyFormatting`] over the live selection.
    ApplyFormattingPatches {
        patches: Vec<TextAttrsPatch>,
    },
    /// Issue #1340 — footnotes become endnotes, endnotes footnotes: the text
    /// with all that stands in it, the references where they are. One undo
    /// step, none where there is no such note. In review mode the old
    /// reference is struck and the new one inserted. Answers
    /// `SelectionChanged`; an open note stays open as what it is now. Refused
    /// with `NoSuchTarget`: `This` with no note at the caret, or only notes
    /// whose reference is struck already; with `ControlContentLocked`: only
    /// notes whose reference a control locks.
    ConvertNotes {
        notes: NotesToConvert,
    },
    /// Issue #1240 — the selected paragraphs go past the block above (`up`) or
    /// below them, in the body, a cell or a story; with the selection inside a
    /// table its rows do. A table is one block, and so is a content control
    /// around several. The selection goes along. One undo step, none at the
    /// first or the last place. Answers `SelectionChanged`. Refused with
    /// `UnsupportedHere` for a paragraph with a section break and for one
    /// that would tear a field apart, with `CannotTrackChange` in review mode
    /// for paragraphs and for a row that cannot be recorded.
    MoveParagraphs {
        up: bool,
    },
    /// Issue #1237 — Change Picture: `image` takes the place of the picture at
    /// `(path, at)` of `story`, or of the frame of one that is only linked.
    /// Its place in the text, wrap, turn, link, title, border and width stay,
    /// the height follows the new file's proportions; its crop and its
    /// description go. One undo step.
    ReplacePicture {
        path: BlockPath,
        at: u32,
        image: ImageBlob,
        #[serde(default)]
        story: Vec<TextBoxHop>,
    },
    /// Issue #1348 — what the paragraph or character style `style_id` says,
    /// what it has from the styles it is based on included, for the dialog
    /// that edits it. A pure read; replies [`crate::Event::StyleProperties`],
    /// an id that names no style of the document and none of Word's own (which
    /// answer with what they will look like, issue #1262) `NoSuchTarget`.
    GetStyleProperties {
        style_id: String,
    },
    /// Issue #1300 — deletes the user's own paragraph or character style
    /// `style_id`: its text goes to the style it was based on, and so do the
    /// styles based on it. Word's own ones stay (`InvalidArgument`).
    DeleteStyle {
        style_id: String,
    },
    /// Issue #1356 — Word's Layout > Split Table: the innermost table the
    /// selection is in is cut in front of its first selected row. The rows
    /// from there on are a table of their own, like the first in all but its
    /// rows, behind an empty paragraph the caret goes into; at the first row
    /// that paragraph comes in front of the whole table. One undo step.
    /// Answers `SelectionChanged`. Refused with `NoSuchTarget` outside a
    /// table, with `UnsupportedHere` where a content control around rows would
    /// be torn apart, with `CannotTrackChange` in review mode.
    SplitTable,
    /// Issue #1355 — split the cells of the rectangle `from_row..=to_row` by
    /// `from_col..=to_col` (grid columns, like [`Command::MergeCells`]; one
    /// cell: any place of it), each into `columns` by `rows`; with
    /// `merge_first` they become one cell before. The columns share the cell's
    /// width evenly, a merged cell split into as many as it covers gets those
    /// back. New rows come in below the cell's own, and the other cells of that
    /// row are merged over them. What is in a cell stays in its first part.
    /// Refused with `UnsupportedHere`: a merged cell over several rows in a
    /// number of rows that is no divisor of them, and what cannot be merged
    /// first; with `OutOfRange`: more rows or columns than a table can have.
    /// One undo step, none when nothing changes.
    SplitCells {
        table_path: BlockPath,
        from_row: u32,
        from_col: u32,
        to_row: u32,
        to_col: u32,
        columns: u32,
        rows: u32,
        #[serde(default)]
        merge_first: bool,
    },
    /// Issue #1239 — the selected text, dragged with the mouse, is let go at
    /// the point `at` of page `page` (its own device pixels, like
    /// [`Command::PlaceCaretAtPoint`]): it goes from where it was to there,
    /// with `copy` it stays there too. A cut and a paste in one undo step, by
    /// their rules, in the story that is open; what was moved is selected at
    /// its new place. Answers `SelectionChanged`. Nothing changes where the
    /// place lies in the selection, or without selected text (cells, a picture
    /// and a part of a formula are no text). Refused with `ControlContentLocked`
    /// / `ControlLocked` where a content control holds the text or the place;
    /// the text is still where it was then.
    DropSelection {
        page: u32,
        at: Point,
        copy: bool,
        /// The place, for the journal: a replay has no page to look it up on.
        #[serde(default)]
        to: Option<LogicalPos>,
    },
}

/// Issue #1340 — the notes [`Command::ConvertNotes`] is about.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum NotesToConvert {
    /// The open note, else the one whose reference is selected or beside the
    /// caret, as for [`Command::GoToNote`].
    This,
    /// Every footnote.
    Footnotes,
    /// Every endnote.
    Endnotes,
    /// Every note, each to the other kind.
    All,
}

/// Issue #1339 — how the footnotes or the endnotes are numbered: what
/// [`Command::SetNoteNumbering`] gives them, and what
/// [`crate::BridgeSectionGeometry`] says those of a section have.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct NoteNumbering {
    /// A `w:numFmt` value (`decimal`, `arabicAlpha`), or `custom` for the one
    /// `pattern` says.
    pub format: String,
    /// A `w:format` pattern, its first numbers: `١, ٢, ٣, ...`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub pattern: Option<String>,
    /// The first number, also of a count that begins anew.
    pub start_at: u32,
    pub restart: LineNumberRestart,
}

/// Issue #1050 — where in a header or footer the page number stands.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum PageNumberPlace {
    Left,
    Center,
    Right,
}

/// Issue #866 — what a cross-reference repeats of its target.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ReferenceContent {
    /// The text of a heading, an item or a bookmark; a whole caption.
    Text,
    /// The paragraph's number with the levels above it that the place of
    /// the reference needs.
    Number,
    /// The number as the paragraph shows it.
    NumberAlone,
    /// The number with every level above it.
    FullNumber,
    Page,
    /// "above" or "below".
    Position,
    /// "Figure 3".
    LabelAndNumber,
    CaptionText,
    NoteNumber,
    /// A note's number, set like a note mark.
    NoteMark,
}

/// Issue #1035 — the number of the chapter in front of a caption's own; issue
/// #1194 — of a page's.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct CaptionChapter {
    /// The heading a chapter begins with: 1 is Heading 1, 9 the last.
    pub level: u8,
    pub separator: ChapterSeparator,
}

/// Issue #1035 — what stands between a chapter's number and the one counted
/// in it (Word's five).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ChapterSeparator {
    /// 2-1
    #[default]
    Hyphen,
    /// 2.1
    Period,
    /// 2:1
    Colon,
    /// 2—1
    EmDash,
    /// 2–1
    EnDash,
}

/// Issue #866 — how a caption writes its number: the `\*` switch of its
/// `SEQ` field.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum CaptionNumber {
    /// 1, 2, 3
    Arabic,
    /// a, b, c
    LowerLetter,
    /// A, B, C
    UpperLetter,
    /// i, ii, iii
    LowerRoman,
    /// I, II, III
    UpperRoman,
    /// The letters in dictionary order: أ, ب, ت
    ArabicAlpha,
    /// The letters in their numeric order: أ, ب, ج
    ArabicAbjad,
}

/// Issue #847 — which formatting a [`Command::ClearFormatting`] clears.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ClearFormattingScope {
    /// The toolbar's Clear All Formatting.
    All,
    /// Ctrl+Space.
    Character,
    /// Ctrl+Q.
    Paragraph,
}

/// Issue #847 — what a [`Command::ChangeCase`] makes of the letters.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum LetterCaseChange {
    /// Shift+F3: the next of lowercase, capitalized, UPPERCASE.
    Cycle,
    Sentence,
    Lower,
    Upper,
    EachWord,
    Toggle,
}

/// Issue #848 — what a [`Command::FormatSelection`] does.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum SelectionFormat {
    /// Sides of the PAGE: each paragraph's direction decides whether that
    /// is its start or its end. The alignment keys toggle, as in Word for
    /// the web: when every paragraph is aligned so already they go back to
    /// their start side, and that side's own key makes them justified.
    /// `SetParagraphAlign`, the toolbar's command, never toggles.
    AlignLeft,
    AlignCenter,
    AlignRight,
    AlignJustify,
    /// The next / previous half-inch stop; a list item's level.
    IndentMore,
    IndentLess,
    SpacingSingle,
    SpacingOneAndHalf,
    SpacingDouble,
    /// On; off when every paragraph already shows that kind of list. Below the
    /// first level of a list: that level of it (issue #1478).
    BulletList,
    NumberedList,
    /// The next / previous size of the size list, each run from its own.
    FontLarger,
    FontSmaller,
    /// One point up / down.
    FontPointUp,
    FontPointDown,
}

/// Issue #845 — what to look for, and how strictly. The matching rules are
/// the engine's (`engine::find`): letters compare without regard to case,
/// the kashida never counts, accents always do.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct FindQuery {
    pub text: String,
    /// Capitals count.
    #[serde(default)]
    #[tsify(optional)]
    pub match_case: bool,
    /// Neither end of a match lies inside a word.
    #[serde(default)]
    #[tsify(optional)]
    pub whole_words: bool,
    /// Arabic vowel marks (harakat, tanween, shadda, the small alef) and
    /// Hebrew points count.
    #[serde(default)]
    #[tsify(optional)]
    pub match_harakat: bool,
    /// ا أ إ آ are one letter, so are ي ى and ة ه.
    #[serde(default)]
    #[tsify(optional)]
    pub same_letters: bool,
}

/// Issue #845 — which match [`Command::GoToMatch`] goes to.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum MatchTarget {
    /// The first one that starts at or after the start of the selection,
    /// from the document's start when none does: what typing in the search
    /// box does, so a longer query stays on the match it was on.
    #[default]
    FromSelection,
    /// The next one after the selection, the first after the last.
    Next,
    /// The one before the selection, the last before the first.
    Previous,
    /// The one with this place in the results list.
    Index { index: u32 },
}

/// Issues #846 / #149 — a place inside the document.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DocumentPlace {
    /// A bookmark; `_top` is the start of the document.
    Bookmark { name: String },
    /// A heading ([`crate::OutlineHeading::path`]).
    Heading { path: BlockPath },
    /// Issue #264 — the text comment `id` is about, in the body or in a
    /// header, footer, note or text box. No link can point there.
    Comment { id: u32 },
}

/// Issue #846 — where a link goes ([`Command::SetLink`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum LinkAddress {
    /// An absolute address with its scheme (`https://…`, `mailto:…`).
    Url { url: String },
    /// A heading gets a hidden `_Hlk…` bookmark when it has none.
    Place { place: DocumentPlace },
}

/// Issue #708 — the band a [`Command::EnterHeaderFooter`], or a switch of
/// the open band's kind of page ([`Command::SetTitlePage`]), resolved to:
/// the top-level block that owns the page's section (any block of the
/// section) and the page's slot role. Layout-free input for the replay.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct HeaderFooterSlot {
    pub section_block: u32,
    pub role: crate::BridgeHfRole,
}

/// Issue #79 — additive patch for [`Command::SetTableProperties`]. Each
/// field is optional; `None` = leave as is. Grows one optional field per
/// newly-authorable `<w:tblPr>` property.
///
/// Issue #864 — and one part per tab of Word's Table Properties dialog
/// (`rows`, `columns`, `cells`), so the dialog's OK is ONE command and one
/// undo step whatever it changed. A patch that changes nothing is no undo
/// step.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TablePropertiesPatch {
    /// `<w:bidiVisual>` — right-to-left visual column order (grid
    /// column 1 rightmost). Purely visual: logical cell order is kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub bidi_visual: Option<bool>,
    /// `<w:jc>` — the table between the margins.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub alignment: Option<TableAlignment>,
    /// `<w:tblLook>` — all six options at once.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub style_options: Option<TableStyleOptions>,
    /// `<w:tblInd>` in points, from the start margin; negative into it.
    /// Laid out only for a start-aligned table, like Word.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub indent_pt: Option<f32>,
    /// `<w:tblW>` — the table's preferred width. Points and percentages
    /// scale the columns to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub width: Option<TableWidth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub rows: Option<TableRowsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub columns: Option<TableColumnsPatch>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub cells: Option<TableCellsPatch>,
    /// `<w:tblCellMar>` — the margins of every cell without its own (issue
    /// #919).
    #[serde(skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub cell_margins: Option<CellMarginSides>,
}

/// Wire shape for `engine::CellBorders` — per-edge strokes for one
/// cell or paragraph. Phase 5 PR 3b: cell-level only; the `inside_*` edges
/// apply only at table level and have no wire path yet.
///
/// In [`Command::SetCellBorders`] a side that is absent has no line; in
/// [`crate::TableCellsPatch`] it stays as it is and a stroke of style `None`
/// takes the line away, and [`crate::TablePropertiesReport`] says so in the
/// same words, an absent one being a line the cells do not share.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgeCellBorders {
    pub top: Option<BridgeBorderStroke>,
    pub left: Option<BridgeBorderStroke>,
    pub bottom: Option<BridgeBorderStroke>,
    pub right: Option<BridgeBorderStroke>,
    /// Issue #1067 — `<w:tl2br>`: from the top left corner to the bottom
    /// right one. Absent in a command: it stays as it is, also in
    /// [`Command::SetCellBorders`]. Cells only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub tl2br: Option<BridgeBorderStroke>,
    /// `<w:tr2bl>`: from the top right corner to the bottom left one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub tr2bl: Option<BridgeBorderStroke>,
    /// Issue #824 — the line between two paragraphs in one box
    /// (`<w:between>`). Paragraphs only: a cell and a page have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub between: Option<BridgeBorderStroke>,
}

/// Issue #657 — some of the edges of a paragraph's borders.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct BorderEdges {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
    pub between: bool,
}

/// Issue #1375 — the lines around the paragraphs of a style
/// ([`BridgeStyleProperties::borders`]): its edges `edges` are to look like
/// `lines`, absent there: no line, as in [`Command::SetParagraphBorders`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ParagraphBordersPatch {
    pub lines: BridgeCellBorders,
    pub edges: BorderEdges,
}

/// Wire shape for `engine::BorderStroke` — one edge. `size_eighth_pt`
/// is `<w:sz>` (eighths of a point, OOXML unit). `color: None` is the
/// automatic colour.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgeBorderStroke {
    pub style: BridgeBorderStyle,
    pub size_eighth_pt: u16,
    pub color: Option<Color>,
    /// Issue #824 — points between the line and the text of a paragraph
    /// (`w:space`, 0 to 31). Absent in a command: the edge keeps its own, a
    /// new one gets Word's (1 above and below the text, 4 beside it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub space_pt: Option<u16>,
    /// Issue #1170 — a paragraph's or a page's box has a shadow
    /// (`w:shadow`). Absent in a command: the edge keeps what it has; said,
    /// it is Word's "Box" or "Shadow", so not its "3-D" (`w:frame`). Absent
    /// in an answer: the edge is 3-D, the selected paragraphs differ, or it
    /// is a cell's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub shadow: Option<bool>,
}

/// Issue #998 — Word's "Apply to" in Page Setup
/// ([`Command::SetPageSetup`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum PageSetupScope {
    /// The section `at` is in, else every one the selection touches ("This
    /// section", "Selected sections").
    #[default]
    Selection,
    WholeDocument,
    /// Issue #1076 — from `at`, else from the caret or the start of the
    /// selection, to the end of the document. Refused in a table cell
    /// (`ErrorKind::InTableCell`): no section begins there.
    ThisPointForward,
    /// Issue #1076 — the selected text; a table it reaches goes along whole.
    /// Refused without one (`ErrorKind::NoSelection`).
    SelectedText,
}

impl PageSetupScope {
    fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Issue #865 — what [`Command::SetPageBorders`] changes; an absent field
/// leaves the value as it is.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct PageBordersPatch {
    /// The sides that have a line afterwards; none of them = no page
    /// border. Absent: the sides that have one now, or all four of a page
    /// without a border (so a width alone draws the box).
    #[tsify(optional)]
    pub sides: Option<PageBorderSides>,
    /// `None` (the style) = no page border.
    #[tsify(optional)]
    pub style: Option<BridgeBorderStyle>,
    /// `w:sz`, `2 ..= 96` eighths of a point.
    #[tsify(optional)]
    pub size_eighth_pt: Option<u16>,
    #[tsify(optional)]
    pub color: Option<BorderColor>,
    /// Issue #1170 — Word's settings "Shadow" and "Box".
    #[tsify(optional)]
    pub shadow: Option<bool>,
}

/// Issue #865 — the sides of a page. Physical: Word's page borders do not
/// follow the text direction.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct PageBorderSides {
    pub top: bool,
    pub left: bool,
    pub bottom: bool,
    pub right: bool,
}

/// Issue #865 — a line's colour.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum BorderColor {
    /// Word's "Automatic" (`w:color="auto"`).
    Automatic,
    Rgb(Color),
}

/// Issue #865 — Word's "Apply to" for [`Command::SetPageBorders`], and what
/// `BridgeSectionGeometry::page_border_pages` reads back.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum PageBorderPages {
    #[default]
    WholeDocument,
    /// Only the document's first page.
    FirstPage,
    /// Every page but the document's first.
    AllExceptFirstPage,
    /// The section containing the position, on the pages it shows its
    /// borders on already (`w:display` stays). Read back: the sections'
    /// borders differ, none of the others describes the document.
    ThisSection,
}

/// Issue #865 — what [`Command::SetLineNumbering`] sets; an absent field
/// keeps the section's value (a section without numbers: every line, from
/// 1, at the automatic distance, restarting on each page).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct LineNumberingPatch {
    #[tsify(optional)]
    pub restart: Option<LineNumberRestart>,
    /// "Count by", `1 ..= 100`: only multiples of it are shown.
    #[tsify(optional)]
    pub count_by: Option<u32>,
    /// "Start at", `1 ..= 32767`: the first number of a count.
    #[tsify(optional)]
    pub start_at: Option<u32>,
    /// "From text", points, `0 ..= 1584`; `0` = Word's "Auto".
    #[tsify(optional)]
    pub distance_pt: Option<f32>,
}

/// Issue #865 — a paragraph's drop cap: what [`Command::SetDropCap`] makes,
/// and what `Event::SelectionChanged.drop_cap` reads back.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgeDropCap {
    pub kind: DropCapKind,
    /// "Lines to drop", `1 ..= 10`.
    pub lines: u32,
    /// "Distance from text", points, `0 ..= 1584`.
    pub distance_pt: f32,
    /// The letter's font id (as `TextAttrsPatch::font_family`); absent: the
    /// font of the text.
    #[serde(default)]
    #[tsify(optional)]
    pub font_family: Option<String>,
}

/// Issue #865 — `<w:framePr w:dropCap>`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum DropCapKind {
    #[default]
    None,
    /// Inside the text, whose first lines wrap around it.
    Dropped,
    /// In the margin in front of the text.
    InMargin,
}

/// Issue #865 — the size of a drop cap, see [`Command::SetDropCap`].
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct DropCapMeasure {
    /// The frame's one line (`w:line`, exact), twips.
    pub height_twips: i32,
    /// The letter (`w:sz`), half-points.
    pub half_points: u32,
    /// How far the letter is lowered (`-w:position`), half-points.
    pub lowered: i32,
}

/// Issue #1080 — where the text of a section's pages stands between the top
/// and the bottom margin, in Word's words (`w:val="both"` is "Justified").
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum PageVerticalAlignment {
    #[default]
    Top,
    Center,
    /// A full page's paragraphs are spread from margin to margin; any other
    /// page is `Top`.
    Justified,
    Bottom,
}

/// Issue #865 — `<w:lnNumType w:restart>`; issue #1339 — `<w:numRestart>` of the
/// notes.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum LineNumberRestart {
    #[default]
    EachPage,
    EachSection,
    Continuous,
}

/// Sprint 5 (UI Edition) — list kind for [`Command::ToggleList`].
/// `Off` clears the paragraph's `list_item`; `Bullet` / `Number` run
/// the numbering synthesis path (`DocumentTree::toggle_list_on_range`,
/// Sprint 13 #12) that mints/reuses an idempotent `<w:abstractNum>` /
/// `<w:num>` template.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ListKind {
    #[default]
    Off,
    Bullet,
    Number,
}

/// Issue #744 — what [`Command::SetListNumbering`] does.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ListNumbering {
    /// Start the count again at the item: it and the rest of its list move
    /// to a fresh `<w:num>` over the same definition, with a
    /// `<w:lvlOverride><w:startOverride>` (the level's start) on every
    /// level, as Word writes it.
    Restart,
    /// Continue the closest PREVIOUS list of the same kind (same abstract
    /// definition, or both bulleted / both decimal): the item and the rest
    /// of its list are rebound to that list's numId.
    Continue,
    /// Issue #1222 — as `Restart`, with the number `value` at the item, 0 to
    /// 32767; any other is refused with `OutOfRange`.
    StartAt { value: u32 },
}

/// Issue #1224 — how the headings number themselves
/// ([`Command::SetHeadingNumbers`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct HeadingNumbers {
    /// What stands in front of the number of a Heading 1, `Chapter`; empty for
    /// nothing. The deeper ones have none.
    #[serde(default)]
    pub word: String,
    /// In the digits Arabic text is written with, `١`.
    #[serde(default)]
    pub arabic_digits: bool,
}

/// Issue #1224 — what the headings show ([`crate::Event::Numbering`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum HeadingNumbering {
    /// No numbers.
    #[default]
    Off,
    /// Those [`Command::SetHeadingNumbers`] gives.
    Own { numbers: HeadingNumbers },
    /// Numbers of the document's own.
    Other,
}

/// Issue #1221 — a list format: what [`Command::SetListFormat`] gives, and
/// what [`crate::Event::Numbering`] says the caret's item has.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(tag = "type", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ListFormat {
    /// The same sign in front of every item.
    Bullet { text: String },
    /// `before`, the item's number, `after`: `(1)`.
    Number {
        /// A `w:numFmt` value (`decimal`, `arabicAlpha`), or `custom` for the
        /// one `pattern` says.
        format: String,
        /// A `w:format` pattern, its first numbers: `١, ٢, ٣, ...`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[tsify(optional)]
        pattern: Option<String>,
        before: String,
        after: String,
    },
    /// The markers of all nine levels.
    Levels { scheme: ListScheme },
}

/// Issue #1221 — a format of the document's lists ([`crate::Event::Numbering`]).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ListFormatInUse {
    pub format: ListFormat,
    /// What its first three items show.
    pub first: Vec<String>,
}

/// Issue #1223 — the markers of a list's levels, by its first three.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ListScheme {
    /// `1.` `1.1.` `1.1.1.`
    Outline,
    /// `1)` `a)` `i)`
    Brackets,
    /// `❖` `➢` `▪`
    Signs,
    /// `١.` `١.١.` `١.١.١.`
    ArabicOutline,
    /// `١)` `أ)` `(١)`
    Arabic,
}

/// Sprint 4 (UI Edition) — page orientation enum for
/// [`Command::SetPageOrientation`]. Portrait keeps the section's
/// page dimensions as-is when width ≤ height; Landscape forces
/// width > height. The handler swaps when needed and is a no-op
/// when the page already matches.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum PageOrientation {
    #[default]
    Portrait,
    Landscape,
}

/// Phase 3 (#40) / issue #74 — the authorable section-break kinds for
/// [`Command::InsertSectionBreak`], the full wire mirror of engine
/// `SectionType`. `EvenPage` / `OddPage` begin the new section on the
/// next even/odd-NUMBERED page — the paginator emits one blank filler
/// page (which PAGE fields count) when the incoming page's parity
/// mismatches.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum SectionBreakKind {
    #[default]
    NextPage,
    Continuous,
    EvenPage,
    OddPage,
}

/// Phase 3 (#39) — which margin band a header/footer command targets.
/// Issue #80 widened it to every editable STORY: `Footnote` / `Endnote`
/// name a note story on `SelectionChanged.editing_story` (entered by
/// clicking into a note band or by `InsertFootnote` / `InsertEndnote`;
/// left with `ExitHeaderFooter`). `EnterHeaderFooter` rejects the two
/// note areas with `Event::Error` — notes are entered by content, not
/// by page zone. Issue #83 — `TextBox` names a text-box story (entered
/// by clicking into the box or by `InsertTextBox`); `EnterHeaderFooter`
/// rejects it the same way.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum HeaderFooterArea {
    #[default]
    Header,
    Footer,
    Footnote,
    Endnote,
    TextBox,
}

/// Issue #43 — the field kinds [`Command::InsertField`] authors.
/// `Page` renders the page's formatted number, `NumPages` the
/// document's total page count (forces full pagination on documents
/// that carry one), `Date` today's date per the shell-injected render
/// date (`M/d/yyyy`, Word's en default). Issue #77 — `Time` the
/// shell-injected clock (`h:mm am/pm`), `FileName` the document name
/// the shell opened / will save (`OpenDocument.name`), `Author` the
/// `docProps/core.xml` creator. Issue #827 — `LongDate` today's date with the
/// month's name, `HijriDate` the same in the Umm al-Qura calendar. Issue #1317
/// — `ChapterTitle` the text of the Heading 1 the place is under, in a header
/// or a footer the one of each page.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum FieldKind {
    #[default]
    Page,
    NumPages,
    Date,
    Time,
    FileName,
    Author,
    LongDate,
    HijriDate,
    ChapterTitle,
}

/// Issue #81 — the `TOC` field switches [`Command::InsertToc`] authors.
/// Defaults are Word's Insert › Table of Contents: `TOC \o "1-3" \h \z \u`.
///
/// Issue #214 — no struct-level `#[serde(default)]`: every field is always
/// populated (`@nge/core`'s `insertToc` merges `DEFAULT_TOC_SWITCHES` under
/// the caller's overrides on the TS side before dispatch, so the wire
/// payload is never partial). A struct-level default would make tsify-next
/// render every field as optional in the generated `.d.ts` for no reason.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct TocSwitches {
    /// `\o "min-max"` — heading outline levels collected (1-based,
    /// clamped to 1..=9). `outline_max == 0` omits `\o`.
    pub outline_min: u8,
    pub outline_max: u8,
    /// `\h` — entries hyperlink to their headings.
    pub hyperlinks: bool,
    /// `\z` — hide tab leaders / numbers in Web layout.
    pub hide_in_web: bool,
    /// `\u` — also collect paragraphs by their direct outline level.
    pub use_outline_levels: bool,
    /// `false` emits `\n` (no page numbers).
    pub page_numbers: bool,
}

impl Default for TocSwitches {
    fn default() -> Self {
        Self {
            outline_min: 1,
            outline_max: 3,
            hyperlinks: true,
            hide_in_web: true,
            use_outline_levels: true,
            page_numbers: true,
        }
    }
}

/// Sprint 11 (#13) — wire shape for one `<w:pPr><w:tabs><w:tab>`
/// entry. `position_pt` is layout pt (1/72 in) at scale=1 — the
/// engine model unit. Kind mirrors `engine::TabKind`.
///
/// Issue #145 — `leader` is additive: `None` (omitted / `undefined`
/// from TS — see the `tsify-next` `Option<T>` convention) means
/// "leave this stop's leader as it is," so a caller that only edits
/// position (the Ruler drag path) can never silently clear a TOC
/// entry's dot leader. An explicit `Some(BridgeTabLeader::None)` is
/// the deliberate clear. The read-back (`EditorState.tab_stops`)
/// always sends a concrete `Some` — this optionality only matters on
/// the way in, through `Command::SetTabStops`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct BridgeTabStop {
    pub position_pt: f32,
    pub kind: BridgeTabKind,
    pub leader: Option<BridgeTabLeader>,
}

/// Sprint 11 (#13) — wire shape for `engine::TabKind`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum BridgeTabKind {
    #[default]
    Left,
    Center,
    Right,
    Decimal,
    /// `<w:clear>` — explicit "no tab at this position", used to
    /// defeat an inherited tab stop from the style cascade.
    Clear,
    /// Issue #808 — a bar tab: a vertical rule, not a stop. Carried so an
    /// edit of the paragraph's other stops keeps it.
    Bar,
}

/// Issue #145 — wire shape for `engine::TabLeader` (`<w:tab w:leader>`
/// / `ST_TabTlc`). Mirrors the engine enum one-for-one so the Ruler can
/// round-trip a TOC entry's dot / hyphen / underscore / heavy /
/// middle-dot leader without lossy translation.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum BridgeTabLeader {
    #[default]
    None,
    Dot,
    Hyphen,
    Underscore,
    Heavy,
    MiddleDot,
}

/// Sprint 2 (UI Edition) hotfix — anchor side for `InsertRow` /
/// `InsertColumn`. The previous `after_row: u32` / `after_col: u32`
/// shape could not represent "insert before row/column 0" because the
/// wire type is unsigned; callers were forced into `0 - 1` math that
/// would either underflow in Rust or be rejected by serde when
/// arriving as a negative `Number`. Tsify renders this enum as
/// `"Before" | "After"`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum InsertSide {
    #[default]
    After,
    Before,
}

/// Wire shape for `engine::BorderStyle`: the line styles of `ST_Border`
/// (ECMA-376 Part 1, §17.18.2). A variant's name IS the token of the file
/// but for its first letter; engine-wasm `border_wire` reads it that way
/// (issue #657).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum BridgeBorderStyle {
    #[default]
    Single,
    Double,
    Dotted,
    Dashed,
    None,
    Thick,
    Triple,
    DashSmallGap,
    DotDash,
    DotDotDash,
    DashDotStroked,
    ThinThickSmallGap,
    ThickThinSmallGap,
    ThinThickThinSmallGap,
    ThinThickMediumGap,
    ThickThinMediumGap,
    ThinThickThinMediumGap,
    ThinThickLargeGap,
    ThickThinLargeGap,
    ThinThickThinLargeGap,
    Wave,
    DoubleWave,
    ThreeDEmboss,
    ThreeDEngrave,
    Outset,
    Inset,
    /// One of Word's picture borders (`apples`, ...). Only read back: an
    /// edge sent with it stays as it is.
    Art,
}

/// Browser/runtime capabilities advertised to the engine at `Init`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ClientCapabilities {
    pub shared_array_buffer: bool,
    pub offscreen_canvas: bool,
    pub simd: bool,
    pub device_pixel_ratio: f32,
}

/// Target PDF/A (or PDF/X, PDF/UA) conformance level for `ExportPdf`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum PdfConformance {
    /// Issue #849 — no conformance target: an ordinary PDF, what File >
    /// Print hands to the browser's print dialog. The colours of a CMYK
    /// picture go to the printer as they are; a conforming profile says how
    /// they look in sRGB (issue #192).
    Plain,
    A1b,
    A2u,
    X3,
    /// Issue #360 — PDF/UA-1 (ISO 14289-1) on a PDF/A-2u base: the
    /// tagged (accessible) export — structure tree, marked content,
    /// artifacts, `/Lang`, figure `/Alt`. Validates as both PDF/A-2u and
    /// PDF/UA-1. The plain `A2u` export stays untagged (and smaller).
    Ua1,
}

/// Issue #221 — the host-facing mirror of `engine::DefaultPageSize`
/// (issue #109): the page-size preset [`OpenDocument`]'s `defaults` field
/// selects as the fallback for any `<w:sectPr>` that omits `<w:pgSz>`.
/// `engine-wasm` maps this 1:1 onto the engine type when routing into
/// `format_docx::read_docx_with_settings`; kept as its own bridge enum
/// (rather than re-exporting the engine one) because `bridge` does not
/// depend on `engine` — see the crate's dependency list.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum DefaultPageSize {
    #[default]
    A4,
    Letter,
}

/// Issue #221 — host-chosen fallbacks for [`OpenDocument`], threaded to
/// `format_docx::read_docx_with_settings` (issues #109 / #179). Every
/// field `None` (the `#[default]`, and what an omitted `OpenDocument.
/// defaults` behaves as) reproduces the plain `read_docx` entry point
/// byte-for-byte — no behaviour change for a caller that never sets this.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct DocumentDefaults {
    /// The [`DefaultPageSize`] fallback for a `<w:sectPr>` missing
    /// `<w:pgSz>`. `None` ⇒ the crate default (`A4`).
    pub page_size: Option<DefaultPageSize>,
    /// The effective `<w:widowControl>` for a paragraph whose resolved
    /// widow/orphan control is never specified anywhere in the cascade.
    /// `None` ⇒ the crate default (`true`, Word's own application
    /// default); `Some(false)` is the strict ECMA-376 reading (an absent
    /// element is NOT applied).
    pub widow_control: Option<bool>,
}

/// Issue #348 — host overrides for the `.docx` reader's resource limits
/// ([`Command::OpenDocument`]'s `limits`). `None` keeps the reader's
/// default for that bound (`format_docx::PackageLimits::DEFAULT`: 64 MiB
/// per part, 128 MiB per package, 10 000 entries, XML depth 256,
/// 4 000 000 elements per part).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct PackageLimitsOverride {
    #[serde(default)]
    #[tsify(optional)]
    pub max_part_bytes: Option<u64>,
    #[serde(default)]
    #[tsify(optional)]
    pub max_total_bytes: Option<u64>,
    #[serde(default)]
    #[tsify(optional)]
    pub max_entries: Option<u32>,
    #[serde(default)]
    #[tsify(optional)]
    pub max_xml_depth: Option<u32>,
    #[serde(default)]
    #[tsify(optional)]
    pub max_xml_elements: Option<u64>,
    /// Issue #496 — "Open what can be read": a `.docx` the reader refuses as
    /// damaged is read as far as it goes, and
    /// [`crate::Event::DocumentLoaded`]'s `warnings` say what is lost. Only
    /// when the user asked for it, and under a new name: the shell never
    /// writes over the file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub repair: Option<bool>,
}

/// A sparse patch of inline text attributes — `None` fields are left
/// Issue #21 — patch for a style's `<w:pPr>` half. A pragmatic subset
/// of the paragraph surface (alignment / direction / line spacing /
/// indents / shading); borders, tab stops and numbering stay
/// per-paragraph concerns. `None` preserves the current value.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[tsify(into_wasm_abi, from_wasm_abi)]
pub struct BridgeParaPropertiesPatch {
    pub alignment: Option<Alignment>,
    pub direction: Option<Direction>,
    /// Word "Multiple" line spacing; `1.0` = single.
    pub line_spacing_multiplier: Option<f32>,
    pub indent_start_pt: Option<f32>,
    pub indent_end_pt: Option<f32>,
    /// Positive = first-line indent, negative = hanging.
    pub first_line_pt: Option<f32>,
    /// Issue #815 — the space above / below the style's paragraphs.
    #[serde(default)]
    pub space_before_pt: Option<f32>,
    #[serde(default)]
    pub space_after_pt: Option<f32>,
    pub shading: Option<Color>,
}

/// Issue #21 — patch for a style's `<w:rPr>` half (engine `SpanStyle`
/// mirror). `None` preserves.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[tsify(into_wasm_abi, from_wasm_abi)]
pub struct BridgeSpanStylePatch {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<UnderlineStyle>,
    pub strike: Option<bool>,
    pub font_size: Option<f32>,
    /// As [`TextAttrsPatch::color`]: transparent = "Automatic".
    pub color: Option<Color>,
    pub bg_color: Option<Color>,
    pub font_family: Option<String>,
    pub caps: Option<bool>,
    pub small_caps: Option<bool>,
    /// Issue #430 — which script slot `font_size` / `bold` / `italic` /
    /// `font_family` write ([`TextAttrsPatch::font_slot`]'s rule); absent =
    /// [`FontSlot::Both`].
    #[serde(default)]
    #[tsify(optional)]
    pub font_slot: Option<FontSlot>,
    /// Issue #917 — as [`TextAttrsPatch::effects`]: hidden text, character
    /// spacing, scale and position.
    #[serde(default)]
    #[tsify(optional)]
    pub effects: Option<TextEffectsPatch>,
    /// Issue #1375 — as [`TextAttrsPatch::script`].
    #[serde(default)]
    #[tsify(optional)]
    pub script: Option<VerticalScript>,
    /// Issue #1375 — a language tag, for the text of the script it is written
    /// in (`ar-EG`: complex-script text), whatever `font_slot` says.
    #[serde(default)]
    #[tsify(optional)]
    pub language: Option<String>,
}

/// Issue #21 — the `ModifyStyle` payload. `based_on` re-parents when
/// `Some`; `clear_based_on: Some(true)` detaches the parent (two fields
/// because three states matter and `Option<Option<T>>` has no stable
/// JSON encoding through tsify); both absent leaves the parent alone.
/// Issue #1300 — a base that is based on the style itself is refused
/// (`InvalidArgument`), and so is a `display_name` that is taken
/// (`StyleNameTaken`) or none (`StyleNameInvalid`).
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[tsify(into_wasm_abi, from_wasm_abi)]
pub struct BridgeStyleProperties {
    pub para_props: Option<BridgeParaPropertiesPatch>,
    pub run_props: Option<BridgeSpanStylePatch>,
    pub based_on: Option<String>,
    pub clear_based_on: Option<bool>,
    pub display_name: Option<String>,
    /// Issue #1348 — `run_props` for the complex-script set alone (font, size,
    /// bold, italic), so that both sets change in one step. In a box, like the
    /// two below: every command is as large as the largest one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub complex_script: Option<Box<BridgeSpanStylePatch>>,
    /// Issue #1348 — the settings of the Paragraph dialog, laid over
    /// `para_props`: a value the style shows already is not written, one the
    /// style it is based on gives is left to that one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub paragraph: Option<Box<ParagraphPropertiesPatch>>,
    /// Issue #1375 — exactly the tab stops its paragraphs are to show, as in
    /// [`Command::SetTabStops`]: what the style it is based on gives is left to
    /// that one. Of a paragraph style alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub tab_stops: Option<Vec<BridgeTabStop>>,
    /// Issue #1375 — lines around its paragraphs. One the style it is based on
    /// has is left to that one. Of a paragraph style alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub borders: Option<Box<ParagraphBordersPatch>>,
    /// Issue #1300 — the style of the paragraph behind one of its own; of a
    /// paragraph style alone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub next: Option<String>,
}

/// Issue #286 — the attribute a [`Command::ToggleFormatting`] flips.
/// `Superscript` / `Subscript` toggle between that script and `Normal`;
/// `Caps` / `SmallCaps` turning ON clear the other (the toolbar's
/// mutually-exclusive pair).
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum FormattingToggle {
    Bold,
    Italic,
    Underline,
    Strike,
    Superscript,
    Subscript,
    Caps,
    SmallCaps,
}

/// Issues #359 / #104 / #249 — the script slot a [`TextAttrsPatch`]'s
/// `font_size` / `bold` / `italic` / `font_family` write. OOXML keeps a
/// Latin set (`<w:sz>`, `<w:b>`, `<w:i>`, `<w:rFonts w:ascii/w:hAnsi>`)
/// and a complex-script set (`<w:szCs>`, `<w:bCs>`, `<w:iCs>`,
/// `<w:rFonts w:cs>`) per run; Arabic / Hebrew / Thai text formats with
/// the latter.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum FontSlot {
    /// Both sets — Word's ribbon (and the default when the patch names
    /// no slot).
    #[default]
    Both,
    /// The Latin set only (Word's Font dialog, "Latin text").
    Latin,
    /// The complex-script set only — the `cs_only` flag (Word's Font
    /// dialog, "Complex scripts").
    ComplexScript,
    /// Issue #415 — [`FontSlot::Both`], and the font for East Asian text too
    /// (`w:eastAsia`). A font without a slot is taken so when it is loaded and
    /// has East Asian letters, as in Word; the journal says it in this way.
    All,
}

/// unchanged. The resolved counterpart is [`crate::TextAttrs`].
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct TextAttrsPatch {
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub underline: Option<UnderlineStyle>,
    pub strike: Option<bool>,
    pub font_family: Option<String>,
    pub font_size: Option<f32>,
    /// The text's colour. Fully transparent = "Automatic" (issue #1070):
    /// black or white by what the text stands on, whatever its style says.
    pub color: Option<Color>,
    /// The colour behind the text. Fully transparent = none.
    pub bg_color: Option<Color>,
    pub script: Option<VerticalScript>,
    pub language: Option<String>,
    /// `<w:caps/>` — display every character as uppercase. Closes the
    /// audit gap A.H3 noted in `engine-wasm::apply_formatting` — the
    /// engine `SpanStyle.caps` field has existed since Phase 3 but the
    /// interactive bridge surface only just routes a toggle.
    pub caps: Option<bool>,
    /// `<w:smallCaps/>` — same provenance as [`Self::caps`].
    pub small_caps: Option<bool>,
    /// Issue #359 — which script slot `font_size` / `bold` / `italic` /
    /// `font_family` write; absent = [`FontSlot::Both`]. Additive: older
    /// callers omit it and keep setting both, as Word's ribbon does.
    #[serde(default)]
    #[tsify(optional)]
    pub font_slot: Option<FontSlot>,
    /// Issues #857 / #855 — hidden text, character spacing, scale and
    /// position; they apply to text of every script, whatever `font_slot`
    /// says. Additive: absent = unchanged.
    #[serde(default)]
    #[tsify(optional)]
    pub effects: Option<TextEffectsPatch>,
}

/// Issues #857 / #855 — a sparse patch of [`crate::TextEffects`]; values
/// outside Word's range are held inside it.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Default)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
#[serde(default)]
pub struct TextEffectsPatch {
    #[tsify(optional)]
    pub hidden: Option<bool>,
    #[tsify(optional)]
    pub spacing_pt: Option<f32>,
    #[tsify(optional)]
    pub scale_pct: Option<f32>,
    #[tsify(optional)]
    pub position_pt: Option<f32>,
    /// Issue #1208 — a double line through the text and a single one
    /// (`strike`) take each other's place.
    #[tsify(optional)]
    pub double_strike: Option<bool>,
    /// A transparent colour is "Automatic": that of the text.
    #[tsify(optional)]
    pub underline_color: Option<Color>,
    #[tsify(optional)]
    pub outline: Option<bool>,
    #[tsify(optional)]
    pub shadow: Option<bool>,
    #[tsify(optional)]
    pub emboss: Option<bool>,
    #[tsify(optional)]
    pub imprint: Option<bool>,
    /// The style `None` takes the box away.
    #[tsify(optional)]
    pub border: Option<BridgeBorderStroke>,
    /// Issue #912.
    #[tsify(optional)]
    pub emphasis: Option<EmphasisMark>,
    #[tsify(optional)]
    pub kerning_from_pt: Option<f32>,
    #[tsify(optional)]
    pub ligatures: Option<Ligatures>,
}

/// How an inserted image is sized relative to the text area it lands in
/// (issue #720 - Word's rule: natural size, scaled DOWN to fit, never up).
/// The natural size is the pixel size at 96 dpi, or at the density a PNG
/// `pHYs` / JPEG JFIF header declares.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum ImageFit {
    /// The natural size, whatever the room (still within Word's 22 in).
    Original,
    /// The natural size, shrunk to the width of the text column at the
    /// insertion point - the section's column, or the table cell's content
    /// width - keeping the aspect ratio.
    FitWidth,
    /// As `FitWidth`, and also no taller than the page's text area. The UI
    /// default.
    FitPage,
}

/// An encoded image payload plus its intrinsic dimensions.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct ImageBlob {
    #[serde(with = "serde_bytes")]
    #[tsify(type = "Uint8Array")]
    pub bytes: Vec<u8>,
    pub mime: String,
    pub width: u32,
    pub height: u32,
}

/// Issue #1125 — a picture beside the HTML of a paste
/// ([`Command::PasteHtml::media`]): one a copy of ours only names
/// (`data-nge-media`), or the file a page cannot read whose name stands in the
/// HTML of another program (issue #806). What kind of picture it is, its bytes
/// say.
#[derive(Serialize, Deserialize, Tsify, Clone, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub struct PastedPicture {
    /// The key its `<img>` has for it (with a `fingerprint`), else the `src`.
    pub name: String,
    /// The `data-nge-media-fp` beside the key: every document has the same
    /// keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub fingerprint: Option<String>,
    /// How it sits in its frame, where the HTML cannot say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[tsify(optional)]
    pub framing: Option<PictureFraming>,
    #[serde(with = "serde_bytes")]
    #[tsify(type = "Uint8Array")]
    pub bytes: Vec<u8>,
}

/// Keyboard modifier accompanying a selection-extend gesture.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum SelectionModifier {
    None,
    Shift,
    Alt,
    ShiftAlt,
}

/// Epic #555 row 22 — the unit [`Command::SelectUnitsInPage`] selects and
/// grows by: a double-click's word (a text, punctuation or object unit
/// with the separators after it — `engine::words`) or a triple-click's
/// paragraph. Tsify renders it as `"Word" | "Paragraph"`.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum SelectionUnit {
    Word,
    Paragraph,
}

/// Cardinal direction for `Command::MoveCaret` (Backlog #14 — core nav).
/// `Left`/`Right` step one Unicode char in logical order (paragraph-local,
/// hopping across paragraph boundaries at the ends). `Up`/`Down` walk to the
/// adjacent line and snap to the slot nearest the caret's stored ideal-x.
/// `NextCell` / `PrevCell` are the Phase 5 PR 4 cell-traversal motions
/// — Tab / Shift+Tab inside a table. Outside a table they no-op.
#[derive(Serialize, Deserialize, Tsify, Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(feature = "arbitrary", derive(arbitrary::Arbitrary))]
pub enum MoveDirection {
    /// Visual arrow keys. The engine maps these to logical byte motion
    /// using the caret's host paragraph base direction (UAX #9, see
    /// `UX_BEHAVIOR_SPEC.md` §III):
    /// * **LTR paragraph** — `Left` decrements offset, `Right` increments.
    /// * **RTL paragraph** — `Left` increments offset, `Right` decrements.
    ///
    /// The motion unit is a UAX #29 grapheme cluster, not a Unicode
    /// scalar — combining marks (Arabic harakat, Devanagari conjuncts,
    /// emoji ZWJ sequences) traverse as one user-perceived character.
    Up,
    Down,
    Left,
    Right,
    NextCell,
    PrevCell,
    /// Ctrl/Cmd + ArrowLeft (visual). Jump caret to the start of the
    /// previous **word-like** UAX #29 segment in the caret's host
    /// paragraph, after applying the same RTL flip as `Left`. Crosses
    /// paragraph boundaries by jumping to the end of the previous
    /// paragraph.
    WordLeft,
    /// Ctrl/Cmd + ArrowRight (visual). Jump caret to the start of the
    /// next word-like UAX #29 segment, after the RTL flip. Crosses
    /// paragraph boundaries by jumping to offset 0 of the next.
    WordRight,
    /// `Home` — caret to the start of the current visual line. Snaps to
    /// the LineGeom whose `start_byte..end_byte` brackets the caret and
    /// lands on `start_byte`.
    LineHome,
    /// `End` — caret to the end of the current visual line.
    LineEnd,
    /// `Ctrl/Cmd + Home` — caret to the very first paragraph at offset 0.
    DocHome,
    /// `Ctrl/Cmd + End` — caret to the last paragraph at `text.len`.
    DocEnd,
    /// Issue #462 — `PageDown`: caret one viewport height down (the
    /// height of the last `SetViewport`), on the line at that depth,
    /// keeping the ideal-x column like `Down`; the last line when the
    /// document ends sooner. A target past the lazily laid-out band makes
    /// the engine expand the layout before resolving the move.
    PageDown,
    /// `PageUp`: one viewport height up; the first line when the document
    /// starts sooner.
    PageUp,
    /// Issue #739 — `Ctrl/Cmd + ArrowUp` (Word for the web): the caret to
    /// the START of its paragraph; already there, to the start of the
    /// previous paragraph in document order (into / out of table cells,
    /// inside the active story). Logical — the same in an RTL paragraph.
    ParagraphUp,
    /// Issue #739 — `Ctrl/Cmd + ArrowDown`: the caret to the start of the
    /// NEXT paragraph in document order; in the story's last paragraph, to
    /// its end. With `extend` both select paragraph-wise.
    ParagraphDown,
    /// Issue #898 — Escape in an equation: the caret goes behind it. Anywhere
    /// else it stays where it is.
    OutOfEquation,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Issue #57 — `GetSelectionAsClipboard` grew a struct body; the
    /// pre-#57 wire shape (tag only) must still decode, as `None`
    /// (⇒ `.docx` fragment included).
    #[test]
    fn get_selection_as_clipboard_accepts_the_legacy_tag_only_shape() {
        let legacy: Command =
            serde_json::from_value(serde_json::json!({ "type": "GET_SELECTION_AS_CLIPBOARD" }))
                .expect("legacy shape decodes");
        assert!(matches!(
            legacy,
            Command::GetSelectionAsClipboard { include_docx: None }
        ));
        let prefetch: Command = serde_json::from_value(serde_json::json!({
            "type": "GET_SELECTION_AS_CLIPBOARD",
            "include_docx": false,
        }))
        .expect("prefetch shape decodes");
        assert!(matches!(
            prefetch,
            Command::GetSelectionAsClipboard {
                include_docx: Some(false)
            }
        ));
    }

    /// Issue #472 — `SetFontPriority` wire shape: the `FontPriority`
    /// entries ride as `{ script, ids }` with the bridge `Script` spelling.
    #[test]
    fn set_font_priority_wire_shape() {
        let cmd: Command = serde_json::from_value(serde_json::json!({
            "type": "SET_FONT_PRIORITY",
            "priorities": [
                { "script": "Latin", "ids": ["liberation"] },
                { "script": "Arabic", "ids": ["amiri", "noto-naskh"] },
            ],
        }))
        .expect("decodes");
        let Command::SetFontPriority { priorities } = cmd else {
            panic!("expected SetFontPriority");
        };
        assert_eq!(priorities.len(), 2);
        assert!(matches!(priorities[0].script, crate::Script::Latin));
        assert_eq!(priorities[1].ids, ["amiri", "noto-naskh"]);
        let evt = serde_json::to_value(crate::Event::FontPriorityApplied {
            priorities: priorities.clone(),
        })
        .expect("encodes");
        assert_eq!(evt["type"], "FONT_PRIORITY_APPLIED");
        assert_eq!(evt["priorities"][1]["script"], "Arabic");
    }

    /// Issue #845 — a query is its text; every option is off until it is
    /// named. The targets are tagged like every bridge enum.
    #[test]
    fn find_wire_shapes() {
        let find: Command = serde_json::from_value(serde_json::json!({
            "type": "FIND",
            "query": { "text": "cat" },
            "first_row": 0,
            "rows": 50,
        }))
        .expect("decodes");
        let Command::Find { query, .. } = find else {
            panic!("expected Find");
        };
        assert_eq!(
            query,
            FindQuery {
                text: "cat".into(),
                ..FindQuery::default()
            }
        );
        for (to, wire) in [
            (
                MatchTarget::FromSelection,
                serde_json::json!({ "type": "FROM_SELECTION" }),
            ),
            (MatchTarget::Next, serde_json::json!({ "type": "NEXT" })),
            (
                MatchTarget::Index { index: 3 },
                serde_json::json!({ "type": "INDEX", "index": 3 }),
            ),
        ] {
            assert_eq!(serde_json::to_value(to).expect("encodes"), wire);
        }
    }

    /// Issue #221 — `OpenDocument` grew `defaults`; the pre-#221 wire
    /// shape (no `defaults` key at all) must still decode, as `None`
    /// (⇒ `format_docx::read_docx` behaviour, unchanged).
    #[test]
    fn open_document_accepts_the_legacy_no_defaults_shape() {
        let legacy: Command = serde_json::from_value(serde_json::json!({
            "type": "OPEN_DOCUMENT",
            "bytes": [1, 2, 3],
            "format": "docx",
        }))
        .expect("legacy shape decodes");
        assert!(matches!(
            legacy,
            Command::OpenDocument {
                bytes,
                format: DocFormat::Docx,
                name: None,
                defaults: None,
                limits: None,
                password: None,
            } if bytes == vec![1, 2, 3]
        ));

        let with_defaults: Command = serde_json::from_value(serde_json::json!({
            "type": "OPEN_DOCUMENT",
            "bytes": [1, 2, 3],
            "format": "docx",
            "name": "report.docx",
            "defaults": { "page_size": "Letter", "widow_control": false },
        }))
        .expect("issue #221 shape decodes");
        assert!(matches!(
            with_defaults,
            Command::OpenDocument {
                name: Some(ref n),
                defaults: Some(DocumentDefaults {
                    page_size: Some(DefaultPageSize::Letter),
                    widow_control: Some(false),
                }),
                ..
            } if n == "report.docx"
        ));
    }

    /// Issue #399 — `CLOSE_DOCUMENT` gained the host's page setup. The
    /// shape every journal and client wrote before (`{ type }` alone) keeps
    /// decoding, and a close without defaults keeps writing it.
    #[test]
    fn close_document_accepts_the_legacy_unit_shape() {
        let legacy: Command =
            serde_json::from_value(serde_json::json!({ "type": "CLOSE_DOCUMENT" }))
                .expect("legacy shape decodes");
        assert!(matches!(legacy, Command::CloseDocument { defaults: None }));
        assert_eq!(
            serde_json::to_value(&legacy).unwrap(),
            serde_json::json!({ "type": "CLOSE_DOCUMENT" })
        );

        let letter: Command = serde_json::from_value(serde_json::json!({
            "type": "CLOSE_DOCUMENT",
            "defaults": { "page_size": "Letter" },
        }))
        .expect("issue #399 shape decodes");
        assert!(matches!(
            letter,
            Command::CloseDocument {
                defaults: Some(DocumentDefaults {
                    page_size: Some(DefaultPageSize::Letter),
                    widow_control: None,
                }),
            }
        ));
    }

    /// Issue #849 / #850 — the wire shapes the shell sends for Print and
    /// Go to page.
    #[test]
    fn print_and_go_to_page_wire_shapes() {
        let print: Command = serde_json::from_value(serde_json::json!({
            "type": "EXPORT_PDF",
            "conformance": "Plain",
        }))
        .expect("decodes");
        assert!(matches!(
            print,
            Command::ExportPdf {
                conformance: PdfConformance::Plain,
                page_background: None,
            }
        ));
        /* Issue #937 — a print without the page colour. */
        let white: Command = serde_json::from_value(serde_json::json!({
            "type": "EXPORT_PDF",
            "conformance": "Plain",
            "page_background": false,
        }))
        .expect("decodes");
        assert!(matches!(
            white,
            Command::ExportPdf {
                page_background: Some(false),
                ..
            }
        ));
        let go: Command =
            serde_json::from_value(serde_json::json!({ "type": "GO_TO_PAGE", "page": 40 }))
                .expect("decodes");
        assert!(matches!(go, Command::GoToPage { page: 40 }));
    }
}
