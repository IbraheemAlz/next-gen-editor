/**
 * createEditorState — headless Solid primitive that exposes engine state
 * as reactive signals. UI components read these signals to mirror engine
 * state (selection, caret, undo availability, stats, attrs at caret)
 * without subscribing to raw worker events.
 *
 * Each signal is fed by a single subscription to Engine.subscribe(). The
 * subscription is torn down on owner dispose via onCleanup().
 *
 * Authoritative shapes: see `crates/engine-wasm/pkg/engine_wasm.d.ts`.
 *   - `SELECTION_CHANGED` carries: range, caret, direction, rects,
 *     attrs_at_caret, paragraph_alignment, can_undo, can_redo,
 *     selection_kind, attrs_mixed, paragraph_direction, and (issues
 *     #423 / #420) resolved_font_latin, resolved_font_cs, font_source,
 *     slot_formats, caret_font_slot.
 *   - `STATS` is inline: `({ type: "STATS" } & EngineStats)`.
 *   - `PAINTED` carries: dirty, version, paint_ms, document_height,
 *     page_count, is_full_layout, estimated_document_height.
 */
import { createRoot, createSignal, onCleanup, type Accessor } from 'solid-js';
import { caretMoved, type CaretPlacement } from './caretReveal';
import { useEngine, type EngineHandle } from './EngineProvider';
import type { EditorCommands } from './createEditorCommands';
import { errorCommand } from './errorCommand';
import { layoutCacheStatsFrom, type LayoutCacheStats } from './layoutCaches';
import { pageIndexAt, type PageCount } from './pageStack';
import { pageWidthAt100Css } from './pageWidth';
import { methodRefusal, type ProtectionRefusal } from './protection';
import type {
    Alignment,
    AttrsMixed,
    BorderEdges,
    BridgeCellBorders,
    BridgeDropCap,
    BridgeStoryRef,
    BridgeFieldRef,
    Command,
    ControlState,
    EquationState,
    LinkInfo,
    BridgeCellProperties,
    BridgeFontSources,
    BridgeIndent,
    BridgePageMarks,
    BridgeParagraphSpacing,
    BridgeSectionGeometry,
    BridgeSlotFormats,
    BridgeTabStop,
    ChangeBar,
    CheckpointStatus,
    CommentHighlight,
    Direction,
    EngineStats,
    ErrorKind,
    Event,
    ExportNote,
    FilePasswordState,
    FontSlot,
    FontSubstitution,
    LayoutDegraded,
    ListKind,
    PreviousSessionInfo,
    LogicalRange,
    MarkupView,
    ReadWarning,
    SaveNote,
    ProtectionMode,
    RecoveryReport,
    Rect,
    RendererChoice,
    RendererDowngrade,
    SelectionKind,
    StyleGalleryEntry,
    TablePropertiesReport,
    TableStyleTile,
    TextAttrs,
} from './types';
import type { PictureLeftOut } from './pasteNotes';
import { Waiting } from './waiting';

/** Issue #864 — the table style gallery (`Event::TableStyleGallery`). */
export interface TableStyleGallery {
    /** The accent of the built-in tiles: 0 neutral, 1-6 the theme's. */
    accent: number;
    /** The current table's style in that accent, when it comes in accents. */
    styleInAccent: string | undefined;
    /** The seven "Table colour" swatches (CSS). */
    swatches: string[];
    tiles: TableStyleTile[];
}

export interface EditorState {
    /** Current selection (anchor + caret), `undefined` before first SELECTION_CHANGED. */
    selection: Accessor<LogicalRange | undefined>;
    /** Caret rectangle (single Rect — the active caret tip), in absolute
     *  document device px (pages stacked with the paint's gap; x is
     *  page-local). */
    caret: Accessor<Rect | undefined>;
    /**
     * Issue #387 — bumps once per `SELECTION_CHANGED` whose command moved
     * the caret by keyboard or programmatically (navigation, typing, an
     * edit, undo — `reveal_caret`) and as the text an input method composes
     * grows (#132), never for a pointer gesture, Ctrl+A or a zoom. A host
     * scrolls {@link EditorState.caret} into view when it moves
     * (`createCaretReveal`, which `EditorSurface` uses). `0` until the first
     * such event. Issue #557 — and only when the caret actually moved
     * (`caretMoved`: another rect or story, or an edit): a reply that leaves
     * it in place never scrolls.
     */
    caretRevealSeq: Accessor<number>;
    /**
     * Issue #1451 — whether the last such event told of text that an edit left
     * selected: an Undo, a sort. The user was not on the way to the selection's
     * end then, and a host shows the selection, not the caret.
     */
    revealsSelection: Accessor<boolean>;
    /** Per-line selection rectangles in device px. */
    rects: Accessor<Rect[]>;
    /** Resolved text attributes at the caret. */
    attrsAtCaret: Accessor<TextAttrs | undefined>;
    /** Mixed flags across the selection (bold/italic/underline/strike). */
    attrsMixed: Accessor<AttrsMixed | undefined>;
    /**
     * Issue #423 — the family the caret run's LATIN slot resolves to
     * after the full cascade (run name → theme binding → style chain →
     * docDefaults → the layout's default face), as a display name
     * (`"Calibri"`). `undefined` before the first SELECTION_CHANGED or
     * from an engine that predates the field. Unlike
     * `attrsAtCaret().font_family` (the run's own id, else the layout
     * default), this is what Word's font box shows.
     */
    resolvedFontLatin: Accessor<string | undefined>;
    /** Issue #423 — {@link EditorState.resolvedFontLatin} for the
     *  COMPLEX-SCRIPT slot (`w:cs` / `w:cstheme` + the theme's script
     *  entry): what Arabic / Hebrew text at the caret is shaped with. */
    resolvedFontCs: Accessor<string | undefined>;
    /** Issue #423 — where each slot's family came from (`Explicit` /
     *  `Theme` / `Style` / `Default`, and — issue #329 — `Substituted`
     *  when a substitute face serves the named family); a picker marks
     *  `Theme` fonts. Issue #474 — `latin_from_theme` /
     *  `complex_script_from_theme` keep the theme origin of a
     *  `Substituted` slot ("(theme → Carlito)"). */
    fontSource: Accessor<BridgeFontSources | undefined>;
    /** Issue #420 — the caret run's resolved family id / size / bold /
     *  italic PER SCRIPT SLOT — the Font dialog's "Latin text" and
     *  "Complex scripts" seed. */
    slotFormats: Accessor<BridgeSlotFormats | undefined>;
    /** Issue #423 — the slot `attrsAtCaret` reports: `'ComplexScript'`
     *  when the caret sits in Arabic / Hebrew / … text (or a `<w:rtl/>`
     *  run), else `'Latin'`. The toolbar picker shows that slot's family. */
    caretFontSlot: Accessor<FontSlot | undefined>;
    /** Paragraph alignment of the paragraph containing the caret. */
    paragraphAlignment: Accessor<Alignment | undefined>;
    /** Paragraph direction (`Ltr` / `Rtl` / `undefined` when mixed across selection). */
    paragraphDirection: Accessor<Direction | undefined>;
    /** Selection kind — linear span or rectangular table-cell block. */
    selectionKind: Accessor<SelectionKind | undefined>;
    /** Issue #29 — the caret paragraph's style id (`<w:pStyle>`), for a
     *  truthful StylesDropdown active indicator. `undefined` when
     *  detached or before the first SELECTION_CHANGED. */
    paragraphStyleId: Accessor<string | undefined>;
    /** Issue #801 — the character style (`<w:rStyle>`) of what is typed at
     *  the caret, or the one ALL the selected text is in; `undefined` when
     *  there is none. */
    characterStyleId: Accessor<string | undefined>;
    /** Issue #744 — the list level (`<w:ilvl>`, 0-based) of the caret
     *  paragraph, `undefined` when it is in no list (or before the first
     *  SELECTION_CHANGED): what the list numbering menu enables on. */
    listIlvl: Accessor<number | undefined>;
    /** Issue #863 — the kind of list every selected paragraph is in. */
    listKind: Accessor<ListKind | undefined>;
    /** Undo availability. */
    canUndo: Accessor<boolean>;
    /** Redo availability. */
    canRedo: Accessor<boolean>;
    /** Latest engine stats; updates every `REQUEST_STATS` reply. */
    stats: Accessor<EngineStats | undefined>;
    /**
     * Issue #500 - the engine's layout caches (the paragraph cache, #457,
     * and the table box cache, #379) as the latest `STATS` reply reports
     * them: bytes, entry count, lookup counters and the hit ratio since
     * the engine started. `undefined` before the first reply. Moves only
     * when stats are requested (the Dev HUD polls while it is open).
     */
    layoutCacheStats: Accessor<LayoutCacheStats | undefined>;
    /** Last paint timing in ms; updates every PAINTED event. */
    lastPaintMs: Accessor<number>;
    /** Latest paint version — bumps every repaint. */
    paintVersion: Accessor<number>;
    /** Estimated full document height (lazy layout) in pt. */
    estimatedDocumentHeight: Accessor<number>;
    /**
     * Issue #87 — degradation notes of the latest paint (empty on a
     * nominal paint). Non-empty means the layout self-defense fired:
     * the paginator watchdog released a constraint, pinned a churning
     * block or hit the page cap, or an incremental band was demoted to
     * a full reflow. The pixels are on screen either way; surface this
     * in diagnostics (Dev HUD, telemetry), never as a blocking error.
     */
    layoutDegraded: Accessor<LayoutDegraded[]>;
    /**
     * Issue #26 — absolute per-page top offsets + heights in document
     * device px, index-aligned, straight from the paginator. Empty
     * arrays until the first paginated paint. Exact under
     * mixed-orientation sections — consumers must not derive page tops
     * from uniform page-size constants. Issue #280 — `widths` are the
     * per-page widths (device px, index-aligned; empty from a pre-#280
     * engine); a host sizes its page cards from `widths` / `heights`
     * so a zoom visibly resizes the page. Issue #387 — shared like
     * `zoom` (one signal per engine), so a page overlay mounted after the
     * last paint still positions against the live geometry.
     */
    pageGeometry: Accessor<{ tops: number[]; heights: number[]; widths: number[] }>;
    /**
     * Issue #850 — how many pages the document has, as far as the engine has
     * laid it out: `complete: false` means "at least this many" (the layout
     * follows the view), and a page counter must say so rather than show a
     * number that grows while the user scrolls. `undefined` before the first
     * paginated paint. Shared like `zoom`.
     */
    pageCount: Accessor<PageCount | undefined>;
    /**
     * Issue #850 — the page the caret is on, in a header or footer the one
     * whose band is open: its position in the document, 1-based (not the
     * number printed on it, which a section can restart). It can be past
     * `pageCount().laid` for a moment: a jump is answered before the paint
     * that counts its page. `undefined` before the first paginated paint.
     */
    caretPage: Accessor<number | undefined>;
    /**
     * Issue #737 — page 0's width in CSS px AT 100 % ZOOM (A4 portrait:
     * 793.73), derived from the engine's own page width on `PAINTED` and the
     * zoom that paint was made at (`pageWidth.ts`), so it is the same number
     * whatever the page cards are currently doing. `undefined` before the
     * first paginated paint. A host that fits the page to its viewport
     * (`@nge/ui`'s Fit-width mode) reads THIS, never `card width ÷ zoom` —
     * the card and the zoom signal are updated by different events and
     * disagree for a moment after every zoom. Shared like `zoom`.
     */
    pageWidthAt100: Accessor<number | undefined>;
    /** Active renderer reported by the worker at INIT, re-reported by the
     *  engine on every `RECOVERED` (issue #66). */
    renderer: Accessor<string>;
    /**
     * Issue #788 — the words of the selected text (`SELECTION_CHANGED.
     * selection_words`), counted like `stats().word_count`; `undefined`
     * while nothing is selected.
     */
    selectionWords: Accessor<number | undefined>;
    /**
     * Sprint 10 — page geometry of the section under the caret. Drives
     * `PageSetupDialog` prefill (margin / orientation / columns).
     * `undefined` before the first `SELECTION_CHANGED`, or when the
     * caret has no addressable top-level block (defensive).
     */
    sectionGeometry: Accessor<BridgeSectionGeometry | undefined>;
    /** Issue #860 — the page colour and the watermark every page shows;
     *  `undefined` when there is neither. */
    pageMarks: Accessor<BridgePageMarks | undefined>;
    /** Issue #1215 — the document divides words at the ends of its lines. */
    autoHyphenation: Accessor<boolean>;
    /**
     * Sprint 10 — shading + per-edge borders for the active cell when
     * the caret is inside a table. `undefined` outside any table —
     * `CellPropertiesDialog` then falls back to engine defaults.
     */
    cellProperties: Accessor<BridgeCellProperties | undefined>;
    /**
     * Sprint 11 (#13) — custom tab stops of the paragraph under the
     * caret. Empty array when the paragraph inherits the default
     * 0.5-inch grid. Drives the Ruler's tab-stop markers.
     */
    tabStops: Accessor<BridgeTabStop[]>;
    /**
     * Sprint 15 (#13) — `<w:pPr><w:ind>` indentation of the paragraph
     * under the caret, in layout pt. Drives the Ruler's indent-handle
     * read-back (markers jump to the active paragraph's values) and
     * clobber-free commits (dragging one handle preserves the others).
     * All-zero `BridgeIndent` before the first `SELECTION_CHANGED` or
     * when the caret has no addressable paragraph.
     */
    paragraphIndent: Accessor<BridgeIndent>;
    /**
     * Issue #815 — the space before / after (pt) of the paragraphs the
     * selection reaches, as they lay out; a side is `undefined` when they
     * differ (and before the first `SELECTION_CHANGED`).
     */
    paragraphSpacing: Accessor<BridgeParagraphSpacing>;
    /**
     * Issue #345 — the editing restriction the open document enforces
     * (`readOnly` / `comments` / `trackedChanges` / `forms`), or
     * `undefined` for an unrestricted document. Drives the protection
     * badge; the engine refuses whatever the mode does not allow.
     */
    protection: Accessor<ProtectionMode | undefined>;
    /**
     * Issue #449 — the ONE query a control asks to know whether the open
     * document's protection (and whether a header / footer / note / text
     * box story is being edited under it) would refuse what it is about to
     * dispatch. Name the facade members the control calls; the answer is
     * the first refusal among the commands they send (derived from the
     * generated `PROTECTION_ADMITS` table and `FACADE_METHOD_COMMANDS`,
     * never restated), `undefined` when none would be refused. The Original
     * view refuses every edit the same way (#47), and so does locked content
     * (#862). Reactive: it reads {@link EditorState.protection},
     * {@link EditorState.editingStory}, {@link EditorState.markupView} and
     * {@link EditorState.contentControl}.
     * `refusal.title` is the tooltip for the disabled control.
     */
    protectionRefusal: (...methods: (keyof EditorCommands)[]) => ProtectionRefusal | undefined;
    /**
     * Sprint 14 (#14) — engine track-changes recording state.
     * `ReviewControls`'s Track toggle binds its active state to
     * this accessor instead of carrying local Solid state, so a
     * `ToggleTrackChanges` issued by any path (macro, undo, second
     * tab) stays in sync.
     */
    isTrackingChanges: Accessor<boolean>;
    /** Issues #47 / #67 — how the page shows tracked changes. */
    markupView: Accessor<MarkupView>;
    /** The document has a tracked change, shown or not. */
    hasChanges: Accessor<boolean>;
    /** The bars beside the changed lines of a page (from 0) that has a
     *  canvas, in absolute document device px like `rects`: painted by the
     *  engine, listed for a click on one. Shared like `zoom`. */
    changeBars: (page: number) => readonly Rect[];
    /**
     * Issue #41 — per-edge borders of the paragraph under the caret, or
     * `undefined` when it has none set. Feeds the paragraph border
     * picker's prefill so it opens reflecting the live document (mirrors
     * how `cellProperties` feeds the cell border editor).
     */
    paragraphBorders: Accessor<BridgeCellBorders | undefined>;
    /** Issue #657 — the edges where the selected paragraphs have other lines,
     *  or some have none. */
    paragraphBordersMixed: Accessor<BorderEdges | undefined>;
    /** Issue #865 — the caret's paragraph stays out of its section's line
     *  numbering (its own setting, else its style's). */
    lineNumbersSuppressed: Accessor<boolean>;
    /** Issue #865 — the drop cap of the caret's paragraph (kind `'None'`: it
     *  has none), or `undefined` where there can be none: in a list, a
     *  table, a header or note, or a text that does not begin with a letter
     *  that more text follows. */
    dropCap: Accessor<BridgeDropCap | undefined>;
    /**
     * Phase 3 (#39) — the active header/footer story, or `undefined` in
     * body mode. While set, the engine re-roots every caret-relative
     * command into the story; the shell dims the body, outlines the
     * band on the anchor page, and controls whose commands are gated
     * in story mode disable themselves on this accessor (Honest UX —
     * the engine's `Event::Error` backstop is invisible to sighted
     * users by design).
     */
    editingStory: Accessor<BridgeStoryRef | undefined>;
    /**
     * Issue #77 — `true` while the Alt+F9 field-code view is on: fields
     * PAINT `{ INSTRUCTION }` codes in place of results. Pure display
     * state — every `LogicalPos` on the wire stays a source position.
     */
    fieldCodeView: Accessor<boolean>;
    /**
     * Issue #77 — the field the selection addresses: the one it covers
     * exactly (`selected: true` — a click inside a field selects it
     * whole), else the field a collapsed caret touches. `undefined`
     * away from any field. Drives the field-code editor and the
     * "Update fields" affordance in `FieldButtons`.
     */
    fieldAtCaret: Accessor<BridgeFieldRef | undefined>;
    /** Issue #846 — the link the collapsed caret touches, with where it
     *  leads and where it stands on the caret's line (`LinkInfo.rect`). */
    linkAtCaret: Accessor<LinkInfo | undefined>;
    /**
     * Issue #862 - the innermost content control the selection is in: its
     * kind and value, title, locks, colour, and the rects of its content
     * (one per line, absolute document device px like `rects`). `undefined`
     * outside every control. `ContentControls` draws the frame, the list and
     * the calendar from it.
     */
    contentControl: Accessor<ControlState | undefined>;
    /** Issue #898 — the equation the caret is in, or the one that is all of
     *  the selection: its frame (absolute document device px like `rects`),
     *  what it reads as and how it stands. */
    equation: Accessor<EquationState | undefined>;
    /**
     * Issue #52 — the ENGINE's user zoom fraction (`1` = 100 %), read
     * back from `SELECTION_CHANGED.zoom` (every `SET_ZOOM` /
     * `SET_DEVICE_SCALE` answers with one). Shared by every
     * `createEditorState()` on the same engine — see `viewStateFor` — so
     * two zoom widgets can never disagree, and a widget mounted late
     * starts from the live value instead of 100 %.
     */
    zoom: Accessor<number>;
    /**
     * Issue #97 — the boot device scale (`devicePixelRatio × 4/3`) the
     * engine reported on its last `RECOVERED`; `undefined` before any
     * recovery, or when the engine came back cold (no layout config — the
     * shell re-seeds it). Shared like `zoom`.
     */
    deviceScale: Accessor<number | undefined>;
    /**
     * Issue #99 — set when the current worker generation was forced onto
     * Canvas2D after a crash loop on Vello (`RECOVERED.renderer_downgrade`);
     * `undefined` otherwise. Surfaced in the Dev HUD next to `renderer`.
     * Shared like `zoom`.
     */
    rendererDowngrade: Accessor<RendererDowngrade | undefined>;
    /** Issue #444 - the renderer chosen in Settings, and what became of it. */
    rendererChoice: Accessor<RendererChoice>;
    /**
     * Issue #315 — the report of the most recent completed crash recovery
     * (`engine.onRecovery`), `undefined` before any or when the engine
     * offers no recovery report. Feed it to `recoveryNotices()` for the
     * user-facing losses; the Dev HUD shows the raw flags. Shared like
     * `zoom`, so a component mounted after the recovery still sees it.
     */
    lastRecovery: Accessor<RecoveryReport | undefined>;
    /**
     * Issue #333 - whether the engine's event-log checkpoints have been
     * failing past their bounded retries (`engine.onCheckpointStatus`);
     * `false` when the engine reports no checkpoint health. Shared like
     * `zoom`.
     */
    checkpointFailing: Accessor<boolean>;
    /**
     * Issue #390 - the event log's health as the bridge's
     * `Event::CheckpointState` reports it (broadcast on `subscribe()`
     * whenever it changes; seeded from `engine.checkpointStatus`).
     * `ok: false` once the bounded retries of a failed checkpoint
     * (snapshot dispatch / snapshot write) or of the command journal ran
     * out; `journalFailing` marks the journal specifically (recovery would
     * miss commands). Shared like `zoom`.
     */
    checkpointState: Accessor<CheckpointHealth>;
    /**
     * Issue #502 - the 2D-context health of the page canvases as the
     * bridge's `Event::CanvasContext` reports it (broadcast on
     * `subscribe()` whenever a canvas loses or regains its context).
     * `lostPages` is non-empty while some canvas has lost its context and
     * `contextrestored` has not arrived - that page is blank until it
     * does (the worker repaints it on restore). Reset by a recovered
     * worker generation. Shared like `zoom`.
     */
    canvasContext: Accessor<CanvasContextHealth>;
    /**
     * Issue #364 - the most recent `Event::Error` any command answered
     * (engine refusals such as a tracked deletion across a table cell, or
     * a typed `ErrorKind`), with the command that produced it and a
     * running count; `undefined` until the first one. Every error reply
     * moves it - a repeat of the same message is a NEW object - so a UI
     * can show a transient, visible refusal instead of a key press that
     * silently does nothing. Shared like `zoom`.
     */
    lastError: Accessor<EditorError | undefined>;
    /**
     * Issue #388 - the previous page generation's unsaved session, set
     * aside at boot and waiting for Recover / Discard
     * (`engine.recoverPreviousSession` / `discardPreviousSession`);
     * `undefined` when there is none. Shared like `zoom`.
     */
    previousSession: Accessor<PreviousSessionInfo | undefined>;
    /**
     * Issue #406 - the reader's warning report for the document that is
     * open (`DOCUMENT_LOADED.warnings`, coalesced: an entry's `count` says
     * how many identical warnings it stands for). Empty after a clean
     * open, a `.txt` / `.html` open, a `closeDocument()` or a restored
     * previous session; non-empty means the file opened DEGRADED (a
     * clamped page margin, a part read through namespace normalisation,
     * ...) and the UI must say so (`@nge/ui` `OpenWarningsBanner`; feed
     * entries to `describeReadWarning()`). Survives a crash recovery of
     * the same document. Shared like `zoom`.
     */
    openWarnings: Accessor<ReadWarning[]>;
    /**
     * Issue #485 - the writer's report for the LAST save
     * (`DOCUMENT_SAVED.notes`, one entry per kind): characters XML cannot
     * carry that were written as U+FFFD, stale markup written at a clamped
     * position, a content control widened around a wrapper. `[]` for a
     * faithful save, before the first save, after a document open /
     * close and after a restored previous session; non-empty means the
     * file on disk differs from the document on screen and the UI must
     * say so (`@nge/ui` `RecoveryBanner`; feed entries to
     * `describeSaveNote()`). Every save replaces it with a NEW array, so
     * a dismissed notice reappears for the next repaired save. Shared
     * like `zoom`.
     */
    lastSaveNotes: Accessor<SaveNote[]>;
    /**
     * Issue #445 - whether a save writes the file with a password (`Set`).
     * `Forgotten`: the document has one that the engine does not know any more
     * (the page was reloaded: a password is never stored); a save is refused
     * until `cmd.setDocumentPassword()` says it again. Shared like `zoom`.
     */
    filePassword: Accessor<FilePasswordState>;
    /**
     * Issue #190 - what the LAST PDF export left out of the file
     * (`PDF_EXPORTED.notes`, one entry per kind): pictures a PDF cannot
     * carry, damaged or oversized ones, characters no font draws. A print
     * is a PDF export (#849), so it reports here too. `[]` for a complete
     * PDF, before the first export, after a document open / close and
     * after a restored previous session; non-empty means the PDF differs
     * from the document on screen and the UI must say so (`@nge/ui`
     * `RecoveryBanner`; feed entries to `describeExportNote()`). Every
     * export replaces it with a NEW array, so a dismissed notice reappears
     * for the next incomplete one. Shared like `zoom`.
     */
    lastExportNotes: Accessor<ExportNote[]>;
    /**
     * Issue #616 - the pictures the LAST paste that left any behind could
     * not bring in, counted per reason: from the engine's rich-paste reply
     * (`SELECTION_CHANGED.pictures_not_pasted`: over the clipboard budget,
     * an unsupported format, only a web address or a linked file - issue
     * #614) or from the client's own picture paste (issue #613,
     * `EngineClientLike.onPasteNotes`). `[]` until such a paste, and after
     * a document open / close or a restored previous session. Every report
     * is a NEW array, so a dismissed notice reappears for the next one
     * (`@nge/ui` `RecoveryBanner`; feed entries to
     * `describePictureNotPasted()`). Shared like `zoom`.
     */
    lastPasteNotes: Accessor<PictureLeftOut[]>;
    /**
     * Issue #426 - every previous session still waiting for a decision
     * (the archive ring, newest first); `previousSession` is the first.
     */
    previousSessions: Accessor<PreviousSessionInfo[]>;
    /**
     * Issue #329 - the font substitutions the open document's layout
     * makes (a family it names that the editor does not ship, and the
     * loaded face standing in for it: Calibri -> Carlito, Simplified
     * Arabic -> Noto Naskh Arabic), sorted by slot then family; `[]` when
     * nothing is substituted. Fed by `DOCUMENT_LOADED`, by every
     * `FONT_LOADED` (a newly loaded face can start serving a family) and by a
     * `MISSING_GLYPHS` that names a family an edit has brought. Shared like
     * `zoom`.
     */
    fontSubstitutions: Accessor<FontSubstitution[]>;
    /**
     * Issue #387 — the on-canvas highlight of every top-level comment
     * (`Event::CommentHighlights`): per-line rects in absolute document
     * device px, the `caret` / `rects` space. Empty for a document without
     * comments. Shared like `zoom`, so an overlay mounted late starts from
     * the live highlights.
     */
    commentHighlights: Accessor<CommentHighlight[]>;
    /**
     * Issue #658 — the paragraph styles a style menu lists
     * (`Event::StyleGallery`, the reply to `cmd.getStyleGallery()`): in
     * display order, quick styles first, hidden ones left out, names in
     * Word's spelling — the engine decides all of it. `undefined` until
     * the first reply and again after a document opens, closes or is
     * recovered (the list described the previous document): a menu asks
     * again. A reply equal to the current list leaves the signal alone,
     * so an open menu's rows are not re-created. Shared like `zoom`.
     */
    styleGallery: Accessor<StyleGalleryEntry[] | undefined>;
    /** Issue #801 — the CHARACTER styles of the same reply, the default one
     *  (applying it takes text out of every other) first. */
    characterStyleGallery: Accessor<StyleGalleryEntry[] | undefined>;
    /**
     * Issue #845 — moves whenever the text on the page may have changed: an
     * edit, undo or redo, another markup view (#47:
     * `SELECTION_CHANGED.page_revision`), and a document that opened, closed
     * or was recovered. What it holds means nothing; ask again for anything
     * read from the document (a search, its outline) when it moves. Shared
     * like `zoom`.
     */
    documentRevision: Accessor<number>;
    /**
     * Issue #1377 — moves whenever the styles of the document may have
     * changed: an edit of one, its undo and redo, a document or an engine that
     * is new. What lists them asks again then; typing leaves it alone. Shared
     * like `zoom`.
     */
    stylesRevision: Accessor<number>;
    /** Somebody has waited more than a second for the engine's answer. Shared
     *  like `zoom`. */
    working: Accessor<boolean>;
    /** Issue #864 — the table the selection was in when
     *  `cmd.getTableProperties()` last asked; `undefined` outside a table and
     *  after a document opens / closes. */
    tableProperties: Accessor<TablePropertiesReport | undefined>;
    /** Issue #864 — the last answer to `cmd.getTableStyleGallery()`. */
    tableStyleGallery: Accessor<TableStyleGallery | undefined>;
}

/**
 * Engine-wide view state (issue #52). Unlike the per-call signals in
 * `createEditorState`, these are ONE set of signals per engine handle:
 * they are the single source of truth every zoom control reads, and they
 * must outlive any one component (a widget mounted after the last
 * `SELECTION_CHANGED` would otherwise start stale at 100 %). Created
 * lazily under a detached root; the subscription lives as long as the
 * engine handle, which the shell keeps for the page lifetime.
 */
/** Issue #364 - see `EditorState.lastError`. */
export interface EditorError {
    /** The typed class (`Event::Error.kind`), when the engine set one. */
    kind: ErrorKind | undefined;
    /** The wire name of the command that was refused (`Event::Error.command`,
     *  issue #469; the legacy `<Command>: ` message prefix is the fallback
     *  for a reply without it); `undefined` when neither is present. */
    command: string | undefined;
    /** The engine's message, verbatim. */
    message: string;
    /** Errors seen so far this session (this one included). */
    count: number;
    /** When it arrived (ms since the epoch). */
    at: number;
}

/** Issue #502 - see `EditorState.canvasContext`. */
export interface CanvasContextHealth {
    /** Page indices whose 2D context is lost right now, ascending. */
    lostPages: number[];
    /** Context losses this worker generation has seen. */
    losses: number;
    /** Context restorations this worker generation has seen. */
    restores: number;
}

/** Issue #390 - see `EditorState.checkpointState`. */
export interface CheckpointHealth {
    ok: boolean;
    failures: number;
    journalFailing: boolean;
    lastError: string | undefined;
}

interface PageGeometryState {
    tops: number[];
    heights: number[];
    widths: number[];
}

interface ViewState {
    zoom: Accessor<number>;
    pageGeometry: Accessor<PageGeometryState>;
    pageCount: Accessor<PageCount | undefined>;
    pageWidthAt100: Accessor<number | undefined>;
    commentHighlights: Accessor<CommentHighlight[]>;
    changeBars: (page: number) => readonly Rect[];
    deviceScale: Accessor<number | undefined>;
    rendererDowngrade: Accessor<RendererDowngrade | undefined>;
    rendererChoice: Accessor<RendererChoice>;
    lastRecovery: Accessor<RecoveryReport | undefined>;
    checkpointFailing: Accessor<boolean>;
    checkpointState: Accessor<CheckpointHealth>;
    canvasContext: Accessor<CanvasContextHealth>;
    lastError: Accessor<EditorError | undefined>;
    previousSession: Accessor<PreviousSessionInfo | undefined>;
    openWarnings: Accessor<ReadWarning[]>;
    lastSaveNotes: Accessor<SaveNote[]>;
    filePassword: Accessor<FilePasswordState>;
    lastExportNotes: Accessor<ExportNote[]>;
    lastPasteNotes: Accessor<PictureLeftOut[]>;
    clearOpenWarnings: () => void;
    previousSessions: Accessor<PreviousSessionInfo[]>;
    fontSubstitutions: Accessor<FontSubstitution[]>;
    styleGallery: Accessor<StyleGalleryEntry[] | undefined>;
    characterStyleGallery: Accessor<StyleGalleryEntry[] | undefined>;
    documentRevision: Accessor<number>;
    stylesRevision: Accessor<number>;
    working: Accessor<boolean>;
    tableProperties: Accessor<TablePropertiesReport | undefined>;
    tableStyleGallery: Accessor<TableStyleGallery | undefined>;
    /** The newest `SELECTION_CHANGED` (not a signal). */
    lastSelectionChanged: () => Event | undefined;
}

const viewStates = new WeakMap<EngineHandle, ViewState>();

const NO_RECTS: readonly Rect[] = [];

/** The bars of a long document are looked up by each of its pages. */
function barsByPage(bars: readonly ChangeBar[]): ReadonlyMap<number, readonly Rect[]> {
    const pages = new Map<number, Rect[]>();
    for (const bar of bars) {
        const onPage = pages.get(bar.page);
        if (onPage) onPage.push(bar.rect);
        else pages.set(bar.page, [bar.rect]);
    }
    return pages;
}

/**
 * Issue #406 - forget the open document's reader warnings (the document
 * they describe is gone; issue #485 - and its last save report).
 * `createEditorCommands().closeDocument()` calls this once the engine
 * confirmed the close; the CLOSE_DOCUMENT reply is a plain
 * `SELECTION_CHANGED`, which the shared subscription cannot tell apart
 * from any other. Internal to `@nge/core`.
 */
export function clearOpenWarnings(engine: EngineHandle): void {
    viewStateFor(engine).clearOpenWarnings();
}

/** Issue #658 — two gallery replies describe the same list (the reply is
 *  plain JSON from the worker, so a structural comparison is exact). */
function sameGallery(
    a: StyleGalleryEntry[] | undefined,
    b: StyleGalleryEntry[] | undefined,
): boolean {
    if (a === b) return true;
    if (a === undefined || b === undefined) return false;
    return JSON.stringify(a) === JSON.stringify(b);
}

/** f32 → f64 noise (`1.100000023841858`) would defeat the `<select>`'s
 *  preset matching; four decimals is far below any zoom step. */
function roundZoom(z: number): number {
    return Math.round(z * 10_000) / 10_000;
}

function viewStateFor(engine: EngineHandle): ViewState {
    const existing = viewStates.get(engine);
    if (existing) return existing;
    const state = createRoot(() => {
        const [zoom, setZoom] = createSignal(1);
        const [deviceScale, setDeviceScale] = createSignal<number | undefined>(undefined);
        /* Issue #240 — seeded from the engine and fed by its change feed:
           a downgrade persisted across reloads is in force from boot,
           before any RECOVERED event exists. */
        const [rendererDowngrade, setRendererDowngrade] = createSignal<
            RendererDowngrade | undefined
        >(engine.rendererDowngrade);
        engine.onRendererDowngrade?.((d) => setRendererDowngrade(d));
        const [rendererChoice, setRendererChoice] = createSignal<RendererChoice>(
            engine.rendererChoice ?? { chosen: undefined },
        );
        engine.onRendererChoice?.((choice) => setRendererChoice(choice));
        /* Issue #315 — fed AFTER the client folded the worker reply into
           its report (the RECOVERED event arrives before that). */
        const [lastRecovery, setLastRecovery] = createSignal<RecoveryReport | undefined>(
            engine.lastRecovery,
        );
        /* Issue #406 - the open document's reader warnings. A crash
           recovery of the SAME document keeps them (the degraded read is
           what the restored model holds); restoring the previous session
           swaps the document, so its open's warnings no longer apply. */
        const [openWarnings, setOpenWarnings] = createSignal<ReadWarning[]>([]);
        /* Issue #485 - the last save's write notes; a new document (open,
           close, restored session) leaves nothing to report about. */
        const [lastSaveNotes, setLastSaveNotes] = createSignal<SaveNote[]>([]);
        /* Issue #445 - told ahead of the reply of the command that changed it. */
        const [filePassword, setFilePassword] = createSignal<FilePasswordState>(
            engine.filePassword ?? 'None',
        );
        /* Issue #190 - the last PDF export's missing pictures and text. */
        const [lastExportNotes, setLastExportNotes] = createSignal<ExportNote[]>([]);
        /* Issue #616 - the last paste's left-behind pictures (engine reply
           or the client's own picture paste); a new document drops them. */
        const [lastPasteNotes, setLastPasteNotes] = createSignal<PictureLeftOut[]>([]);
        engine.onPasteNotes?.((notes) => {
            if (notes.length > 0) setLastPasteNotes([...notes]);
        });
        engine.onRecovery?.((report) => {
            setLastRecovery(() => report);
            if (report.cause === 'session-restore') {
                setOpenWarnings([]);
                setLastSaveNotes([]);
                setLastExportNotes([]);
                setLastPasteNotes([]);
            }
        });
        engine.onMoreLost?.((report) => setLastRecovery(() => report));
        /* Issue #333 - checkpoint health, seeded then fed by the client. */
        const toHealth = (s: CheckpointStatus | undefined): CheckpointHealth => ({
            ok: s?.failing !== true,
            failures: s?.failures ?? 0,
            journalFailing: s?.journalFailing === true,
            lastError: s?.lastError,
        });
        const [checkpointState, setCheckpointState] = createSignal<CheckpointHealth>(
            toHealth(engine.checkpointStatus),
        );
        /* Issue #390 - fed by the client's status feed (it also resets on
           a respawned worker) AND by the typed bridge event itself. */
        engine.onCheckpointStatus?.((s) => setCheckpointState(toHealth(s)));
        const checkpointFailing: Accessor<boolean> = () => !checkpointState().ok;
        /* Issue #502 - a respawned worker generation holds fresh canvases:
           nothing is lost and its counters start at zero. */
        const noCanvasLoss = (): CanvasContextHealth => ({ lostPages: [], losses: 0, restores: 0 });
        const [canvasContext, setCanvasContext] = createSignal<CanvasContextHealth>(noCanvasLoss());
        /* Issue #388 - the unsaved previous session, seeded then fed. */
        const [previousSession, setPreviousSession] = createSignal<
            PreviousSessionInfo | undefined
        >(engine.previousSession);
        engine.onPreviousSession?.((p) => setPreviousSession(p));
        const [previousSessions, setPreviousSessions] = createSignal<PreviousSessionInfo[]>(
            engine.previousSessions ?? (engine.previousSession ? [engine.previousSession] : []),
        );
        engine.onPreviousSessions?.((p) => setPreviousSessions(p));
        /* Issue #329 - what the open document's layout substitutes. */
        const [fontSubstitutions, setFontSubstitutions] = createSignal<FontSubstitution[]>([]);
        /* Issue #364 - every `Event::Error` reply, with its command. */
        const [lastError, setLastError] = createSignal<EditorError | undefined>(undefined);
        let errorCount = 0;
        /* Issue #26 / #387 — the paginator's page geometry, shared. */
        const [pageGeometry, setPageGeometry] = createSignal<PageGeometryState>({
            tops: [],
            heights: [],
            widths: [],
        });
        /* Issue #850 — an equal count is no change: every keystroke paints. */
        const [pageCount, setPageCount] = createSignal<PageCount | undefined>(undefined, {
            equals: (a, b) =>
                a?.laid === b?.laid && a?.complete === b?.complete && a?.total === b?.total,
        });
        /* Issue #737 — page 0's width at 100 %, from the paint's own zoom. */
        const [pageWidthAt100, setPageWidthAt100] = createSignal<number | undefined>(undefined);
        /* Issue #387 — every commented range's highlight rects. */
        const [commentHighlights, setCommentHighlights] = createSignal<CommentHighlight[]>([]);
        const [changeBars, setChangeBars] = createSignal(barsByPage([]));
        /* Issue #658 — the style menu's list; an equal reply is no change. */
        const [styleGallery, setStyleGallery] = createSignal<StyleGalleryEntry[] | undefined>(
            undefined,
            { equals: sameGallery },
        );
        const [characterStyleGallery, setCharacterStyleGallery] = createSignal<
            StyleGalleryEntry[] | undefined
        >(undefined, { equals: sameGallery });
        /** The list described the document that was open. */
        const forgetStyles = () => {
            setStyleGallery(undefined);
            setCharacterStyleGallery(undefined);
        };
        /* Issue #845 — a respawned engine or another document may count
           from the number the last one stopped at, so it is only compared,
           never shown. */
        const [documentRevision, setDocumentRevision] = createSignal(0);
        let engineRevision: number | undefined;
        const [stylesRevision, setStylesRevision] = createSignal(0);
        let engineStyles: number | undefined;
        const [working, setWorking] = createSignal(false);
        const waiting = new Waiting<Command>(setWorking);
        engine.observeCommands?.(waiting);
        /* Issue #864 — the table tools' read-backs. */
        const [tableProperties, setTableProperties] = createSignal<
            TablePropertiesReport | undefined
        >(undefined);
        const [tableStyleGallery, setTableStyleGallery] = createSignal<
            TableStyleGallery | undefined
        >(undefined);
        let lastSelectionChanged: Event | undefined;
        engine.subscribe((evt: Event) => {
            if (evt.type === 'RECOVERED') waiting.forget();
            if (evt.type === 'SELECTION_CHANGED') {
                lastSelectionChanged = evt;
                const revision = evt.page_revision ?? evt.document_revision;
                if (revision !== engineRevision) setDocumentRevision((n) => n + 1);
                engineRevision = revision;
                if (evt.styles_revision !== engineStyles) setStylesRevision((n) => n + 1);
                engineStyles = evt.styles_revision;
            } else if (
                evt.type === 'DOCUMENT_LOADED' ||
                evt.type === 'DOCUMENT_CLOSED' ||
                evt.type === 'RECOVERED'
            ) {
                setDocumentRevision((n) => n + 1);
                engineStyles = undefined;
            }
            if (evt.type === 'PAINTED' && evt.page_tops.length > 0) {
                setPageGeometry({
                    tops: evt.page_tops,
                    heights: evt.page_heights,
                    widths: evt.page_widths ?? [],
                });
                setPageCount({
                    laid: evt.page_tops.length,
                    complete: evt.is_full_layout,
                    total: evt.total_pages,
                });
                /* Issue #737 - the reply to a `SET_ZOOM` fans out BEFORE its
                   repaint's `PAINTED`, so `zoom()` here is the zoom this
                   paint was made at (the shell's `ratio` capture relies on
                   the same order). A paint without widths keeps the last. */
                const w100 = pageWidthAt100Css(
                    evt.page_widths?.[0],
                    zoom(),
                    typeof window !== 'undefined' ? window.devicePixelRatio || 1 : 1,
                );
                if (w100 !== undefined) setPageWidthAt100(w100);
            } else if (evt.type === 'COMMENT_HIGHLIGHTS') {
                setCommentHighlights(evt.highlights);
            } else if (evt.type === 'CHANGE_BARS') {
                setChangeBars(barsByPage(evt.bars));
            } else if (evt.type === 'DOCUMENT_LOADED' || evt.type === 'DOCUMENT_CLOSED') {
                /* The next broadcast (if the new document has comments)
                   repopulates; until then nothing stale is drawn. */
                setCommentHighlights([]);
                setChangeBars(barsByPage([]));
                setLastSaveNotes([]);
                setLastExportNotes([]);
                forgetStyles();
                setTableProperties(undefined);
                setTableStyleGallery(undefined);
                setLastPasteNotes([]);
            } else if (evt.type === 'STYLE_GALLERY') {
                setStyleGallery(evt.paragraph_styles);
                setCharacterStyleGallery(evt.character_styles);
            } else if (evt.type === 'TABLE_PROPERTIES') {
                setTableProperties(evt.table);
            } else if (evt.type === 'TABLE_STYLE_GALLERY') {
                setTableStyleGallery({
                    accent: evt.accent,
                    styleInAccent: evt.style_in_accent,
                    swatches: evt.swatches,
                    tiles: evt.tiles,
                });
            } else if (evt.type === 'DOCUMENT_SAVED') {
                /* Issue #485 - every save replaces the report (a clean
                   save, an HTML / plain-text export, sends none). */
                setLastSaveNotes(evt.notes ?? []);
            } else if (evt.type === 'DOCUMENT_PASSWORD') {
                setFilePassword(evt.state);
            } else if (evt.type === 'PDF_EXPORTED') {
                /* Issue #190 - every export (a print too) replaces the
                   report; a complete one sends none. */
                setLastExportNotes([...(evt.notes ?? [])]);
            }
            if (evt.type === 'ERROR') {
                errorCount += 1;
                setLastError({
                    kind: evt.kind,
                    command: errorCommand(evt),
                    message: evt.message,
                    count: errorCount,
                    at: Date.now(),
                });
            }
            if (evt.type === 'DOCUMENT_LOADED' || evt.type === 'FONT_LOADED') {
                setFontSubstitutions(evt.substituted ?? []);
            } else if (evt.type === 'DOCUMENT_CLOSED') {
                setFontSubstitutions([]);
            } else if (evt.type === 'MISSING_GLYPHS' && evt.substituted) {
                /* Issue #474 - a font that came with an edit. */
                setFontSubstitutions(evt.substituted);
            }
            if (evt.type === 'SELECTION_CHANGED' && (evt.pictures_not_pasted?.length ?? 0) > 0) {
                /* Issue #616 - only a paste that left pictures behind
                   carries the field; every other reply keeps the notice. */
                setLastPasteNotes([...(evt.pictures_not_pasted ?? [])]);
            }
            if (evt.type === 'DOCUMENT_LOADED') {
                /* Issue #406 - every open replaces the report (a clean
                   open, `.txt` / `.html`, sends none). */
                setOpenWarnings(evt.warnings ?? []);
            } else if (evt.type === 'SELECTION_CHANGED' && evt.zoom !== undefined) {
                setZoom(roundZoom(evt.zoom));
            } else if (evt.type === 'ZOOM_PENDING') {
                /* Issue #239 — a `SET_ZOOM` / `SET_DEVICE_SCALE` sent
                   before the engine's first `RENDER_PAGE` answers with
                   this instead of `SELECTION_CHANGED` (there is no
                   selection yet to build one around). Mirror it into the
                   same signals so a zoom control reflects the requested
                   value immediately instead of flashing 100 % until the
                   boot `RENDER_PAGE` + its `SELECTION_CHANGED` land. */
                setZoom(roundZoom(evt.zoom));
                if (evt.device_scale !== undefined) setDeviceScale(evt.device_scale);
            } else if (evt.type === 'CHECKPOINT_STATE') {
                setCheckpointState({
                    ok: evt.ok,
                    failures: evt.failures,
                    journalFailing: evt.journal_failing === true,
                    lastError: evt.last_error,
                });
            } else if (evt.type === 'CANVAS_CONTEXT') {
                setCanvasContext({
                    lostPages: [...(evt.lost_pages ?? [])],
                    losses: evt.losses ?? 0,
                    restores: evt.restores ?? 0,
                });
            } else if (evt.type === 'RECOVERED') {
                setCanvasContext(noCanvasLoss());
                /* Issue #658 — a restored session may be another document. */
                forgetStyles();
                /* Issue #97 — the respawned engine folded the replayed
                   SET_ZOOM / SET_DEVICE_SCALE into its restored config (or
                   came back cold at 100 %); the controls follow IT, not
                   whatever they showed before the trap. */
                setZoom(roundZoom(evt.zoom ?? 1));
                setDeviceScale(evt.device_scale);
                /* Issue #99 — per generation: the client re-sends the
                   downgrade on every forced recovery, so it stays set for
                   the rest of the session once the crash loop tripped. */
                setRendererDowngrade(evt.renderer_downgrade);
            }
        });
        return {
            zoom,
            pageGeometry,
            pageCount,
            pageWidthAt100,
            commentHighlights,
            changeBars: (page: number) => changeBars().get(page) ?? NO_RECTS,
            deviceScale,
            rendererDowngrade,
            rendererChoice,
            lastRecovery,
            checkpointFailing,
            checkpointState,
            canvasContext,
            lastError,
            previousSession,
            openWarnings,
            lastSaveNotes,
            filePassword,
            lastExportNotes,
            lastPasteNotes,
            clearOpenWarnings: () => {
                setOpenWarnings([]);
                /* Issue #485 - and the closed document's save report. */
                setLastSaveNotes([]);
                /* Issue #190 - and what its last PDF left out. */
                setLastExportNotes([]);
                /* Issue #658 - and its style list. */
                forgetStyles();
                /* Issue #616 - and its last paste report. */
                setLastPasteNotes([]);
            },
            previousSessions,
            fontSubstitutions,
            styleGallery,
            characterStyleGallery,
            documentRevision,
            stylesRevision,
            working,
            tableProperties,
            tableStyleGallery,
            lastSelectionChanged: () => lastSelectionChanged,
        };
    });
    viewStates.set(engine, state);
    return state;
}

export function createEditorState(): EditorState {
    const engine = useEngine();
    const view = viewStateFor(engine);

    const [selection, setSelection] = createSignal<LogicalRange | undefined>(undefined);
    const [caret, setCaret] = createSignal<Rect | undefined>(undefined);
    /* Issue #850 — the page it stands on, from 0, as the engine says it: the
       page geometry of a paint is one step behind an edit or a zoom. */
    const [caretOn, setCaretOn] = createSignal<number | undefined>(undefined);
    const [caretRevealSeq, setCaretRevealSeq] = createSignal(0);
    const [revealsSelection, setRevealsSelection] = createSignal(false);
    const [rects, setRects] = createSignal<Rect[]>([]);
    const [attrsAtCaret, setAttrsAtCaret] = createSignal<TextAttrs | undefined>(undefined);
    const [attrsMixed, setAttrsMixed] = createSignal<AttrsMixed | undefined>(undefined);
    const [resolvedFontLatin, setResolvedFontLatin] = createSignal<string | undefined>(undefined);
    const [resolvedFontCs, setResolvedFontCs] = createSignal<string | undefined>(undefined);
    const [fontSource, setFontSource] = createSignal<BridgeFontSources | undefined>(undefined);
    const [slotFormats, setSlotFormats] = createSignal<BridgeSlotFormats | undefined>(undefined);
    const [caretFontSlot, setCaretFontSlot] = createSignal<FontSlot | undefined>(undefined);
    const [paragraphAlignment, setParagraphAlignment] = createSignal<Alignment | undefined>(undefined);
    const [paragraphDirection, setParagraphDirection] = createSignal<Direction | undefined>(undefined);
    const [selectionKind, setSelectionKind] = createSignal<SelectionKind | undefined>(undefined);
    const [paragraphStyleId, setParagraphStyleId] = createSignal<string | undefined>(undefined);
    const [characterStyleId, setCharacterStyleId] = createSignal<string | undefined>(undefined);
    const [listIlvl, setListIlvl] = createSignal<number | undefined>(undefined);
    const [listKind, setListKind] = createSignal<ListKind | undefined>(undefined);
    const [canUndo, setCanUndo] = createSignal(false);
    const [canRedo, setCanRedo] = createSignal(false);
    const [stats, setStats] = createSignal<EngineStats | undefined>(undefined);
    const [lastPaintMs, setLastPaintMs] = createSignal(0);
    const [paintVersion, setPaintVersion] = createSignal(0);
    const [estimatedDocumentHeight, setEstimatedDocumentHeight] = createSignal(0);
    const [layoutDegraded, setLayoutDegraded] = createSignal<LayoutDegraded[]>([]);
    const [renderer, setRenderer] = createSignal(engine.renderer);
    const [selectionWords, setSelectionWords] = createSignal<number | undefined>(undefined);
    const [sectionGeometry, setSectionGeometry] =
        createSignal<BridgeSectionGeometry | undefined>(undefined);
    const [pageMarks, setPageMarks] =
        createSignal<BridgePageMarks | undefined>(undefined);
    const [autoHyphenation, setAutoHyphenation] = createSignal(false);
    const [cellProperties, setCellProperties] =
        createSignal<BridgeCellProperties | undefined>(undefined);
    const [tabStops, setTabStops] = createSignal<BridgeTabStop[]>([]);
    const ZERO_INDENT: BridgeIndent = { start_pt: 0, end_pt: 0, first_line_pt: 0 };
    const [paragraphIndent, setParagraphIndent] = createSignal<BridgeIndent>(ZERO_INDENT);
    const NO_SPACING: BridgeParagraphSpacing = {
        before_pt: undefined,
        after_pt: undefined,
        line: undefined,
        start_pt: undefined,
        end_pt: undefined,
        align: undefined,
        left_pt: undefined,
        right_pt: undefined,
    };
    const [paragraphSpacing, setParagraphSpacing] =
        createSignal<BridgeParagraphSpacing>(NO_SPACING);
    const [isTrackingChanges, setIsTrackingChanges] = createSignal(false);
    const [markupView, setMarkupView] = createSignal<MarkupView>('ALL_MARKUP');
    const [hasChanges, setHasChanges] = createSignal(false);
    const [protection, setProtection] = createSignal<ProtectionMode | undefined>(undefined);
    const [paragraphBorders, setParagraphBorders] =
        createSignal<BridgeCellBorders | undefined>(undefined);
    const [paragraphBordersMixed, setParagraphBordersMixed] =
        createSignal<BorderEdges | undefined>(undefined);
    const [lineNumbersSuppressed, setLineNumbersSuppressed] = createSignal(false);
    const [dropCap, setDropCap] = createSignal<BridgeDropCap | undefined>(undefined);
    const [editingStory, setEditingStory] =
        createSignal<BridgeStoryRef | undefined>(undefined);
    const [fieldCodeView, setFieldCodeView] = createSignal(false);
    const [fieldAtCaret, setFieldAtCaret] =
        createSignal<BridgeFieldRef | undefined>(undefined);
    const [contentControl, setContentControl] = createSignal<ControlState | undefined>(undefined);
    const [equation, setEquation] = createSignal<EquationState | undefined>(undefined);
    const [linkAtCaret, setLinkAtCaret] = createSignal<LinkInfo | undefined>(undefined);

    /** Issue #557 — the caret the previous `SELECTION_CHANGED` left. */
    let lastPlacement: CaretPlacement | undefined;
    const follow = (evt: Event): void => {
        switch (evt.type) {
            case 'SELECTION_CHANGED': {
                setSelection(evt.range);
                setSelectionWords(evt.selection_words);
                setCaret(evt.caret);
                setCaretOn(evt.caret_page);
                setRects(evt.rects);
                setAttrsAtCaret(evt.attrs_at_caret);
                setAttrsMixed(evt.attrs_mixed);
                /* Issue #423 — an engine predating the per-slot read-back
                   sends empty names (serde default); surface those as
                   "unknown", not as a family called "". */
                setResolvedFontLatin(evt.resolved_font_latin || undefined);
                setResolvedFontCs(evt.resolved_font_cs || undefined);
                setFontSource(evt.font_source);
                setSlotFormats(evt.slot_formats);
                setCaretFontSlot(evt.caret_font_slot);
                setParagraphAlignment(evt.paragraph_alignment);
                setParagraphDirection(evt.paragraph_direction);
                setSelectionKind(evt.selection_kind);
                setParagraphStyleId(evt.paragraph_style_id);
                setCharacterStyleId(evt.character_style_id);
                setListIlvl(evt.list_ilvl);
                setListKind(evt.list_kind);
                setCanUndo(evt.can_undo);
                setCanRedo(evt.can_redo);
                setSectionGeometry(evt.section_geometry);
                setPageMarks(evt.page_marks);
                setAutoHyphenation(evt.auto_hyphenation === true);
                setCellProperties(evt.cell_properties);
                setTabStops(evt.tab_stops);
                setParagraphIndent(evt.paragraph_indent ?? ZERO_INDENT);
                setParagraphSpacing(evt.paragraph_spacing ?? NO_SPACING);
                setIsTrackingChanges(evt.is_tracking_changes);
                setMarkupView(evt.markup_view ?? 'ALL_MARKUP');
                setHasChanges(evt.has_changes === true);
                setProtection(evt.protection);
                setParagraphBorders(evt.paragraph_borders);
                setParagraphBordersMixed(evt.paragraph_borders_mixed);
                setLineNumbersSuppressed(evt.line_numbers_suppressed === true);
                setDropCap(evt.drop_cap);
                setEditingStory(evt.editing_story);
                setFieldCodeView(evt.field_code_view);
                setFieldAtCaret(evt.field_at_caret);
                setContentControl(evt.control);
                setEquation(evt.equation);
                setLinkAtCaret(evt.link_at_caret);
                /* Issue #387 — last, so a reveal effect reads the new caret.
                   Issue #557 — and only when the caret moved: a reply that
                   leaves it where it was keeps the view. */
                const placement: CaretPlacement = {
                    x: evt.caret.x,
                    y: evt.caret.y,
                    h: evt.caret.h,
                    story: evt.editing_story ? JSON.stringify(evt.editing_story) : '',
                    revision: evt.document_revision,
                };
                const moved = caretMoved(lastPlacement, placement);
                const edited = lastPlacement?.revision !== placement.revision;
                lastPlacement = placement;
                if (evt.reveal_caret === true && moved) {
                    setRevealsSelection(edited && evt.rects.length > 0);
                    setCaretRevealSeq((n) => n + 1);
                }
                break;
            }
            case 'COMPOSITION_UPDATED': {
                /* Issue #132 — the caret goes along with what an input method
                   composes, and the view with it. Without one the selection has
                   moved away, or nothing of it shows. */
                const at = evt.caret_behind;
                if (!at) break;
                setCaret(at);
                setCaretOn(pageIndexAt(view.pageGeometry(), at.y));
                const placement: CaretPlacement = {
                    x: at.x,
                    y: at.y,
                    h: at.h,
                    story: lastPlacement?.story ?? '',
                    revision: lastPlacement?.revision,
                };
                const moved = caretMoved(lastPlacement, placement);
                lastPlacement = placement;
                if (moved) {
                    setRevealsSelection(false);
                    setCaretRevealSeq((n) => n + 1);
                }
                break;
            }
            case 'UNDO_STATE_CHANGED': {
                setCanUndo(evt.can_undo);
                setCanRedo(evt.can_redo);
                break;
            }
            case 'RECOVERED': {
                /* Issue #66 — the recovered engine reports the backend it
                   actually paints with; the INIT-time value is stale once
                   a respawned worker re-probed the GPU. */
                setRenderer(evt.renderer);
                break;
            }
            case 'TEXT_INSERTED': {
                setCanUndo(evt.can_undo);
                setCanRedo(evt.can_redo);
                break;
            }
            case 'STATS': {
                /* STATS is inline ({ type: "STATS" } & EngineStats), not nested. */
                const { type: _t, ...statsFields } = evt;
                setStats(statsFields as EngineStats);
                break;
            }
            case 'PAINTED': {
                setLastPaintMs(evt.paint_ms);
                setPaintVersion(evt.version);
                setEstimatedDocumentHeight(evt.estimated_document_height);
                setLayoutDegraded(evt.layout_degraded ?? []);
                break;
            }
            default:
                break;
        }
    };
    /* A control that appears later (a menu, the bar of a selected picture)
       starts from what the engine said last: a protected document locks it at
       once, not from the next keystroke on. No caret moved, nothing to
       reveal. */
    const known = view.lastSelectionChanged();
    if (known?.type === 'SELECTION_CHANGED') follow({ ...known, reveal_caret: false });
    onCleanup(engine.subscribe(follow));

    return {
        selection,
        caret,
        caretRevealSeq,
        revealsSelection,
        rects,
        attrsAtCaret,
        attrsMixed,
        resolvedFontLatin,
        resolvedFontCs,
        fontSource,
        slotFormats,
        caretFontSlot,
        paragraphAlignment,
        paragraphDirection,
        selectionKind,
        paragraphStyleId,
        characterStyleId,
        listIlvl,
        listKind,
        canUndo,
        canRedo,
        stats,
        layoutCacheStats: () => layoutCacheStatsFrom(stats()),
        lastPaintMs,
        paintVersion,
        estimatedDocumentHeight,
        layoutDegraded,
        pageGeometry: view.pageGeometry,
        pageCount: view.pageCount,
        caretPage: () => {
            const on = caretOn();
            return on === undefined || !view.pageCount() ? undefined : on + 1;
        },
        pageWidthAt100: view.pageWidthAt100,
        renderer,
        selectionWords,
        sectionGeometry,
        pageMarks,
        autoHyphenation,
        cellProperties,
        tabStops,
        paragraphIndent,
        paragraphSpacing,
        isTrackingChanges,
        markupView,
        hasChanges,
        changeBars: view.changeBars,
        protection,
        protectionRefusal: (...methods) =>
            methodRefusal(
                {
                    mode: protection(),
                    inStory: editingStory() !== undefined,
                    contentLocked: contentControl()?.content_locked === true,
                    tableLocked: contentControl()?.table_locked === true,
                    original: markupView() === 'ORIGINAL',
                },
                ...methods,
            ),
        paragraphBorders,
        paragraphBordersMixed,
        lineNumbersSuppressed,
        dropCap,
        editingStory,
        fieldCodeView,
        fieldAtCaret,
        contentControl,
        equation,
        linkAtCaret,
        zoom: view.zoom,
        deviceScale: view.deviceScale,
        rendererDowngrade: view.rendererDowngrade,
        rendererChoice: view.rendererChoice,
        lastRecovery: view.lastRecovery,
        checkpointFailing: view.checkpointFailing,
        checkpointState: view.checkpointState,
        canvasContext: view.canvasContext,
        lastError: view.lastError,
        previousSession: view.previousSession,
        openWarnings: view.openWarnings,
        lastSaveNotes: view.lastSaveNotes,
        filePassword: view.filePassword,
        lastExportNotes: view.lastExportNotes,
        lastPasteNotes: view.lastPasteNotes,
        previousSessions: view.previousSessions,
        fontSubstitutions: view.fontSubstitutions,
        commentHighlights: view.commentHighlights,
        styleGallery: view.styleGallery,
        characterStyleGallery: view.characterStyleGallery,
        documentRevision: view.documentRevision,
        stylesRevision: view.stylesRevision,
        working: view.working,
        tableProperties: view.tableProperties,
        tableStyleGallery: view.tableStyleGallery,
    };
}
