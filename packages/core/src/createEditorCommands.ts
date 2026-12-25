/**
 * createEditorCommands — headless Solid primitive that returns a typed
 * facade over Engine.dispatch(). Components call e.g.
 * `cmd.setZoom(1.25)` instead of building Command JSON by hand.
 *
 * Every method here corresponds 1:1 to a variant of `Command` in
 * `crates/bridge/src/command.rs` — the generated TS shapes live in
 * `crates/engine-wasm/pkg/engine_wasm.d.ts`. Add new methods here when
 * the bridge grows; do not let downstream UI assemble raw Command objects.
 * Issue #338 — and classify the method in `facadeMap.ts`: its tsc-checked
 * maps refuse a method that dispatches a command the engine only stubs
 * (`StubCommandType`, generated from `crates/bridge/src/meta.rs`).
 *
 * tsify-next renders `Option<T>` as `T | undefined`. With
 * `exactOptionalPropertyTypes: true` every field must be set explicitly,
 * so `emptyPatch()` provides the canonical zero state for `TextAttrsPatch`.
 *
 * Issue #964 — a method takes a place (`at`, `range`) only to override the
 * engine's own caret / selection: left out, nothing goes on the wire and the
 * ENGINE decides when the command's turn comes. The facade never reads the
 * mirrored selection, which is one reply behind.
 */
import { useEngine, useDocumentDefaults, type EngineHandle } from './EngineProvider';
import {
    goToPlace,
    holdCaret,
    holdThroughZoom,
    moveCaret,
    revealCaretPage,
} from './createCaretReveal';
import { clearOpenWarnings } from './createEditorState';
import { beginZoomAnchor } from './createZoomAnchor';
import { formatPainterFor } from './formatPainter';
import type {
    Command,
    Event,
    DocFormat,
    DocumentDefaults,
    ChangeTarget,
    TextAttrsPatch,
    TextEffectsPatch,
    UnderlineStyle,
    VerticalScript,
    FormattingToggle,
    ClearFormattingScope,
    LetterCaseChange,
    SelectionFormat,
    FontSlot,
    Alignment,
    Direction,
    PdfConformance,
    ImageBlob,
    ImageFit,
    ImageWrapMode,
    TextBoxHop,
    PictureFraming,
    PictureOffset,
    PictureSize,
    ShapeLookPatch,
    ShapePreset,
    ChartData,
    MoveDirection,
    ControlValue,
    LogicalPos,
    LogicalRange,
    MarkupView,
    FormattingMarkNames,
    Rect,
    BlockPath,
    BridgeWatermark,
    PageNumberPlace,
    Color,
    BorderEdges,
    EquationAlign,
    BridgeCellBorders,
    TablePropertiesPatch,
    TableAutoFit,
    TableAxis,
    ParagraphSetting,
    ParagraphSortKey,
    ParagraphValues,
    PastedPicture,
    ProtectionMode,
    TableSortKey,
    TextSeparator,
    ThemeColor,
    BridgeTabStop,
    InsertSide,
    PageOrientation,
    PageSetupScope,
    PageVerticalAlignment,
    SectionBreakKind,
    HeaderFooterArea,
    FieldKind,
    TocSwitches,
    ListKind,
    HeadingNumbers,
    ListFormat,
    ListNumbering,
    BridgeStyleProperties,
    StyleKind,
    BridgeColumn,
    PageBordersPatch,
    PageBorderPages,
    LineNumberingPatch,
    NoteNumbering,
    NotesToConvert,
    BridgeDropCap,
    CaptionChapter,
    CaptionNumber,
    ReferenceContent,
    FindQuery,
    MatchTarget,
    DocumentPlace,
    LinkAddress,
    Point,
} from './types';
import type { LiveCommand } from './facadeMap';
import { insertPictures, PICTURE_FIT } from './pictureFiles';
import { wordFormatOf } from './wordFiles';

/** Issue #339 — the `DocFormat` a file opens as, from its name: Word's four
 *  endings (issue #1193, `wordFiles.ts`), `.txt` → `plain_text`, `.html` /
 *  `.htm` / `.xhtml` → `html`, anything else (and no name) → `docx`. PDF is an
 *  export-only format and never inferred. */
export function docFormatForFileName(name: string | undefined): DocFormat {
    const word = wordFormatOf(name);
    if (word !== undefined) return word;
    const ext = name?.toLowerCase().match(/\.([a-z0-9]+)$/)?.[1];
    switch (ext) {
        case 'txt':
        case 'text':
            return 'plain_text';
        case 'html':
        case 'htm':
        case 'xhtml':
            return 'html';
        /* Issue #567 — a legacy Word 97-2003 `.doc` / `.dot` travels as
         * `docx` too: the engine tells the formats apart by their bytes
         * (a compound file vs a ZIP), never by the name. */
        case 'doc':
        case 'dot':
        default:
            return 'docx';
    }
}

/** Sprint 12 (#11) — paragraph style id. The engine now models real
 *  `<w:styles>` entries on `DocumentTree.styles`; `cmd.applyStyle`
 *  dispatches `Command::ApplyStyle { style_id }` and the engine
 *  cascades the style's `<w:pPr>` into the resolved paragraph
 *  properties. `string` because the live set comes from the loaded
 *  document's stylesheet — not a closed UI enum. */
export type ParagraphStyleId = string;

/** Sprint 5 → 12 — the style menu's PREVIEW values (no command reads
 *  them). Issue #785 — the engine materializes Word's built-in definition
 *  of a style the document lacks (`engine::builtin_styles`), so a new
 *  document's Heading 1 shows; the sizes here follow those definitions
 *  (Title 28 pt, Heading 1 / 2 / 3 20 / 16 / 14 pt, none bold). */
export const STYLE_PRESETS: Record<string, Partial<TextAttrsPatch>> = {
    Normal: { bold: false, italic: false, font_size: 12 },
    Title: { bold: false, italic: false, font_size: 28 },
    Heading1: { bold: false, italic: false, font_size: 20 },
    Heading2: { bold: false, italic: false, font_size: 16 },
    Heading3: { bold: false, italic: false, font_size: 14 },
};

/** Canonical empty `TextAttrsPatch` — every field set to `undefined`. */
export function emptyPatch(): TextAttrsPatch {
    return {
        bold: undefined,
        italic: undefined,
        underline: undefined,
        strike: undefined,
        font_family: undefined,
        font_size: undefined,
        color: undefined,
        bg_color: undefined,
        script: undefined,
        language: undefined,
        caps: undefined,
        small_caps: undefined,
    };
}

/** Issue #221 — canonical empty `DocumentDefaults`, every field
 *  `undefined`. `exactOptionalPropertyTypes` requires both keys present
 *  (as a value or explicit `undefined`) on any object typed as
 *  `DocumentDefaults`, so a partial override spreads onto this — e.g.
 *  `{ ...emptyDocumentDefaults(), page_size: 'Letter' }` — the same
 *  pattern `emptyPatch()` provides for `TextAttrsPatch`. */
export function emptyDocumentDefaults(): DocumentDefaults {
    return { page_size: undefined, widow_control: undefined };
}

/**
 * Issue #705 — what `EditorCommands.setColumns` can set beside the number
 * of columns and the space between them.
 */
export interface ColumnOptions {
    /** Columns of their OWN widths (Word's dialog with "Equal column
     *  width" off), in reading order; the space after the last one is 0.
     *  The list decides the number of columns, and the engine scales it to
     *  the section's text width. Omitted = equal columns. */
    cols?: BridgeColumn[];
    /** Word's "Line between". Omitted = as the section has it. */
    separator?: boolean;
}

/**
 * Issues #874 / #610 — what `EditorCommands.setPageSetup` changes. Every
 * part is optional; one left out stays as it is.
 */
export interface PageSetupPatch {
    /** New paper: its two sides in points, in any order. The page keeps the
     *  way it lies (`orientation` turns it) and its margins. */
    paper?: { width: number; height: number };
    /** The margins turn with the page, as in Word (issue #974). */
    orientation?: PageOrientation;
    /** Word's "Section direction" (see `setSectionDirection`). */
    direction?: Direction;
    /** In points, of the page as it lies in the end; a side left out stays.
     *  In a document with mirrored margins `left` is the inside margin and
     *  `right` the outside one. */
    margins?: { top?: number; right?: number; bottom?: number; left?: number };
    /** Word's "Multiple pages: Mirror margins" — of the whole DOCUMENT; the
     *  other parts are those of sections. Read back on
     *  `sectionGeometry().mirror_margins`. */
    mirrorMargins?: boolean;
    /** Issue #1080 — Word's Layout > "Vertical alignment": where the text
     *  stands between the top and the bottom margin of a page. */
    verticalAlignment?: PageVerticalAlignment;
    /** Issues #998 / #1076 — Word's "Apply to": the sections the selection
     *  touches (default), the whole document, all from the caret on, or the
     *  selected text. The last two get the section breaks they need in the
     *  same undo step. */
    applyTo?: PageSetupScope;
}

/** Issue #964 — a place the caller names. Without one the key stays off the
 *  wire: the engine acts at its own caret or selection. */
const placed = (at?: LogicalPos): { at?: LogicalPos } => (at === undefined ? {} : { at });
const over = (range?: LogicalRange): { range?: LogicalRange } =>
    range === undefined ? {} : { range };

/** Only the parts `setup` names go on the wire. */
function pageSetupCommand(setup: PageSetupPatch, at?: LogicalPos): Command {
    const { paper, orientation, direction, margins, mirrorMargins, verticalAlignment, applyTo } =
        setup;
    return {
        type: 'SET_PAGE_SETUP',
        ...placed(at),
        ...(applyTo && { apply_to: applyTo }),
        ...(paper && { paper: { width_pt: paper.width, height_pt: paper.height } }),
        ...(orientation !== undefined && { orientation }),
        ...(direction !== undefined && { direction }),
        ...(margins && {
            margins: {
                ...(margins.top !== undefined && { top_pt: margins.top }),
                ...(margins.right !== undefined && { right_pt: margins.right }),
                ...(margins.bottom !== undefined && { bottom_pt: margins.bottom }),
                ...(margins.left !== undefined && { left_pt: margins.left }),
            },
        }),
        ...(paper && { paper: { width_pt: paper.width, height_pt: paper.height } }),
        ...(mirrorMargins !== undefined && { mirror_margins: mirrorMargins }),
        ...(verticalAlignment !== undefined && { vertical_alignment: verticalAlignment }),
    };
}

/**
 * Issue #420 — the per-slot formatting `EditorCommands.setSlotFormat`
 * writes: every field optional, only the present ones are applied.
 * `fontFamily` is a font-registry id (`FontRegistry.fonts()[n].id`).
 */
export interface SlotFormatPatch {
    fontFamily?: string;
    fontSize?: number;
    bold?: boolean;
    italic?: boolean;
    /** The line under the text and the one through it; so for text of every
     *  script, whichever slot they ride on, as the effects are. */
    underline?: UnderlineStyle;
    strike?: boolean;
    /** Issues #857 / #855 — hidden text, character spacing, scale and
     *  position; what else is drawn at letters (#1208), and what they ask of
     *  their font (#912). */
    effects?: TextEffectsPatch;
}

/** Issue #853 — which picture a picture tool means: an `ImageRect`'s own
 *  address. */
export interface PictureAddress {
    readonly path: BlockPath;
    readonly at: number;
    readonly story?: TextBoxHop[];
}

/** Which cells "Split Cells" is about and what each becomes (issue #1355). */
export type CellSplit = Omit<Extract<Command, { type: 'SPLIT_CELLS' }>, 'type' | 'table_path'>;

/** Issue #866 — what `insertCaption` writes; unset parts take Word's
 *  defaults (1, 2, 3; below; with the label). */
export interface CaptionOptions {
    label: string;
    text?: string;
    number?: CaptionNumber;
    above?: boolean;
    withoutLabel?: boolean;
    /** Issue #1035 — count in its chapter ("2-1"). */
    chapter?: CaptionChapter | undefined;
    /** Caption the picture at this place instead of what is selected. */
    picture?: LogicalPos | undefined;
}

export interface EditorCommands {
    /* Lifecycle */
    requestStats(): Promise<Event>;
    /** Issue #240 — whether the engine offers `retryGpuRenderer`. */
    readonly canRetryGpuRenderer: boolean;
    /** Issue #240 — forget a GPU crash-loop downgrade and probe the GPU
     *  renderer again. Issue #270 — in place: the engine restarts as a
     *  recovery generation (no reload), so the document, selection, undo
     *  and zoom survive. A no-op when `canRetryGpuRenderer` is false. */
    retryGpuRenderer(): Promise<void>;
    /** Issue #428 - whether the engine offers an in-place `setRenderer`. */
    readonly canSetRenderer: boolean;
    /** Issue #428 - switch the render backend in place (same path as
     *  `retryGpuRenderer`, #270): no reload, the document survives. A
     *  no-op when `canSetRenderer` is false. */
    setRenderer(kind: 'vello' | 'canvas2d'): Promise<void>;
    requestPaint(viewport: Rect, dirty?: Rect): Promise<Event>;

    /* Viewport */
    setZoom(scale: number): Promise<Event>;
    /** Post-boot devicePixelRatio change — updates the device scale the
     *  engine composes with the user zoom (`scale = device × zoom`). */
    setDeviceScale(scale: number): Promise<Event>;
    setViewport(rect: Rect): Promise<Event>;
    expandLayout(targetY: number): Promise<Event>;

    /* History */
    undo(): Promise<Event>;
    redo(): Promise<Event>;

    /* Text mutation */
    insertText(text: string, at?: LogicalPos): Promise<Event>;
    deleteRange(range: LogicalRange): Promise<Event>;
    replaceRange(range: LogicalRange, text: string): Promise<Event>;
    deleteAtCaret(forward: boolean, byWord?: boolean): Promise<Event>;
    /** Split the paragraph. Issue #64 — omit `at` to split at the
     *  engine's LIVE caret (the race-free interactive path). */
    splitParagraph(at?: LogicalPos): Promise<Event>;
    /**
     * Insert a soft line break (Shift+Enter) at `at` (defaults to the
     * current caret). A soft break wraps to the next line WITHOUT
     * splitting the paragraph block — it inserts a U+2028 LINE SEPARATOR
     * into the existing text run, so the layout engine forces a new line
     * there while keeping one paragraph. The first-line indent applies to
     * the paragraph's absolute first line only, so the soft-broken
     * continuation hugs the left indent (Word / Google Docs behaviour).
     * Contrast `splitParagraph`, which creates a new paragraph block.
     */
    insertSoftBreak(at?: LogicalPos): Promise<Event>;

    /* Selection */
    selectAll(): Promise<Event>;
    setSelection(range: LogicalRange, caret: LogicalPos): Promise<Event>;
    extendSelection(to: LogicalPos): Promise<Event>;
    moveCaret(direction: MoveDirection, extend?: boolean): Promise<Event>;

    /* Formatting — `range` defaults to the engine-owned live selection. */
    applyAttrs(attrs: Partial<TextAttrsPatch>, range?: LogicalRange): Promise<Event>;
    /** Issue #420 — `slot` picks the script slot, as for `setFontSize`:
     *  omitted (or `'Both'`, Word's ribbon) = `<w:b>` AND `<w:bCs>`;
     *  `'Latin'` = `<w:b>` only; `'ComplexScript'` = `<w:bCs>` only. */
    setBold(value: boolean, range?: LogicalRange, slot?: FontSlot): Promise<Event>;
    /** Issue #420 — `slot` as for `setBold` (`<w:i>` / `<w:iCs>`). */
    setItalic(value: boolean, range?: LogicalRange, slot?: FontSlot): Promise<Event>;
    setStrike(value: boolean, range?: LogicalRange): Promise<Event>;
    setUnderline(style: UnderlineStyle, range?: LogicalRange): Promise<Event>;
    setVerticalScript(script: VerticalScript, range?: LogicalRange): Promise<Event>;
    /** Issue #420 — `slot` as for `setBold`: `'Latin'` names
     *  `w:ascii` / `w:hAnsi` only, `'ComplexScript'` `w:cs` only (the
     *  Arabic face), omitted / `'Both'` all three. */
    setFontFamily(family: string, range?: LogicalRange, slot?: FontSlot): Promise<Event>;
    /** Issue #359 — `slot` picks the script slot the size writes: omitted
     *  (or `'Both'`) sets Latin AND complex-script text, as Word's ribbon
     *  does; `'Latin'` = `<w:sz>` only; `'ComplexScript'` = `<w:szCs>`
     *  only (Arabic / Hebrew / Thai text). */
    setFontSize(pt: number, range?: LogicalRange, slot?: FontSlot): Promise<Event>;
    /**
     * Issue #420 — family / size / weight / slant of ONE script slot in a
     * single `APPLY_FORMATTING` (one undo step): the Font dialog's
     * "Latin text" (`'Latin'`) or "Complex scripts" (`'ComplexScript'`)
     * section. Only the fields present are written, so a mixed selection
     * keeps everything the user did not touch. A collapsed caret arms
     * the formatting for the next keystroke (pending style), like every
     * formatting helper.
     */
    setSlotFormat(slot: FontSlot, format: SlotFormatPatch, range?: LogicalRange): Promise<Event>;
    /** Issue #1345 — `setSlotFormat` for several slots at once, on the
     *  engine's LIVE selection: ONE change, one undo step. The Font dialog
     *  gives Latin text and complex scripts values of their own with it. */
    setSlotFormats(formats: readonly (readonly [FontSlot, SlotFormatPatch])[]): Promise<Event>;
    setColor(r: number, g: number, b: number, a?: number, range?: LogicalRange): Promise<Event>;
    /** Issue #938 — a colour of the document's theme for the selected text (or
     *  for what is typed next): the file refers to the theme. */
    setTextThemeColor(color: ThemeColor): Promise<Event>;
    setHighlight(r: number, g: number, b: number, a?: number, range?: LogicalRange): Promise<Event>;
    /** `<w:caps/>` — render every glyph uppercase. */
    setCaps(value: boolean, range?: LogicalRange): Promise<Event>;
    /** `<w:smallCaps/>` — render lowercase as smaller uppercase glyphs. */
    setSmallCaps(value: boolean, range?: LogicalRange): Promise<Event>;
    /**
     * Issue #286 — flip `attr` on the engine's LIVE selection. The engine
     * computes the target state from its own style at the caret (+ any
     * armed pending style), never from this shell's mirrored toolbar
     * state, which lags the reply at typing speed. Toolbar toggles and
     * keyboard shortcuts must use this, not `setBold(!isBold())`.
     * `underlineStyle` is the style used when underline turns ON.
     */
    toggleFormatting(attr: FormattingToggle, underlineStyle?: UnderlineStyle): Promise<Event>;

    /* Issues #847 / #848 — all on the engine's LIVE selection (a cell
       rectangle's cells; a bare caret as each describes), one undo step
       each, none when nothing changes. */
    /** `All` (Word's Clear All Formatting: the characters, and Normal for
     *  every paragraph the selection holds whole), `Character` (Ctrl+Space)
     *  or `Paragraph` (Ctrl+Q: back to what the style says). Links,
     *  comments, fields, notes, pictures, language and highlight stay. */
    clearFormatting(scope: ClearFormattingScope): Promise<Event>;
    /** Take up the formatting at the selection's start, a whole
     *  paragraph's own too when the selection holds one. */
    copyFormatting(): Promise<Event>;
    /** Apply what `copyFormatting` took up; at a bare caret, to its word. */
    pasteFormatting(): Promise<Event>;
    /** Change the letters' case; `Cycle` is Shift+F3's next one. */
    changeCase(to: LetterCaseChange): Promise<Event>;
    /** What a formatting key does: align to a side of the page (pressed
     *  again: back; `setParagraphAlign` never toggles), one indent or size
     *  step, line spacing, a list on or off. */
    formatSelection(op: SelectionFormat): Promise<Event>;

    /* Paragraph — `range` defaults to current selection. */
    setParagraphAlign(align: Alignment, range?: LogicalRange): Promise<Event>;
    setParagraphDirection(direction: Direction, range?: LogicalRange): Promise<Event>;

    /* Images — `fit` defaults to `PICTURE_FIT`. */
    insertImage(image: ImageBlob, at: LogicalPos, fit?: ImageFit): Promise<Event>;
    /** Issue #897 — at the engine's own caret, in whatever story is being
     *  edited, in place of a selection; several pictures one behind the other.
     *  One undo step. `readPictures` makes them of files. */
    insertImageAtCaret(image: ImageBlob | readonly ImageBlob[], fit?: ImageFit): Promise<Event>;
    /** Issue #44 — overwrite the display extent of the inline image at
     *  `(path, at)` (its `U+FFFC` sentinel byte offset). Dimensions are
     *  EMU, the model's native `<wp:extent>` unit. */
    resizeImage(
        path: BlockPath,
        at: number,
        widthEmu: number,
        heightEmu: number,
        story?: TextBoxHop[],
    ): Promise<Event>;
    /** Issue #69 — reposition the FLOATING (`<wp:anchor>`) image at
     *  `(path, at)`: both axes become fixed EMU offsets inside their
     *  current reference frames (`relativeFrom` preserved; an alignment /
     *  percentage placement is replaced, `simplePos` switched off). The
     *  engine answers `ERROR` for an inline image — only rects with
     *  `ImageRect.floating` accept a move. */
    moveImage(
        path: BlockPath,
        at: number,
        offsetHEmu: number,
        offsetVEmu: number,
        story?: TextBoxHop[],
    ): Promise<Event>;
    /** Issue #82 — how the text runs around the image at `(path, at)`
     *  (Word's "Wrap Text" menu). Issue #137 — an image in the line of text
     *  stays where it stands on the page when it is made floating, and
     *  `'inline'` puts a floating one back into the line, at its anchor. The
     *  engine answers `ERROR` where the rect says `can_float: false`. */
    setImageWrap(
        path: BlockPath,
        at: number,
        wrap: ImageWrapMode,
        story?: TextBoxHop[],
    ): Promise<Event>;
    /** Issue #44 — query every inline image's on-canvas rect + resize
     *  address. Resolve the `Event` and read `images` when it is an
     *  `IMAGE_RECTS` reply. Issue #206 — pictures inside text-box stories
     *  are listed too: pass a rect's `story` back as the optional `story`
     *  argument of `resizeImage` / `moveImage` / `setImageWrap`. Issue
     *  #573 — while a header / footer is edited its pictures are listed
     *  as well (`story_area` `'Header'` / `'Footer'`, `story_rid` the
     *  part): their `story` is empty, and so is the address they take.
     *  Issue #853 — the same for the footnote / endnote being edited. */
    getImageRects(): Promise<Event>;
    /** Issue #853 — crop, turn and mirror a picture (`SET_IMAGE_FRAMING`);
     *  `frame` carries the size and the place that change with it (a crop
     *  makes the frame smaller, what is left stays where it is). One undo
     *  step, none when nothing changes. An axis `frame.offset` leaves out
     *  keeps its place, an alignment included. */
    setImageFraming(
        picture: PictureAddress,
        framing: PictureFraming,
        frame?: { readonly size?: PictureSize; readonly offset?: PictureOffset },
    ): Promise<Event>;
    /** Issue #853 — what a picture tool asks before it opens (a
     *  `PICTURE_DETAILS` reply): the natural size here and, with `data`,
     *  the picture's file. A pure read. */
    getPictureDetails(picture: PictureAddress, data?: boolean): Promise<Event>;
    /** Issue #896 — describe a picture, a shape or a chart for somebody who
     *  cannot see it (`SET_IMAGE_ALT_TEXT`), or mark it as decorative: a
     *  screen reader then passes it over. One undo step, none when it says
     *  so already. */
    setImageAltText(picture: PictureAddress, text: string, decorative?: boolean): Promise<Event>;
    /** Issue #1237 — another file in the place of a picture, or of the frame
     *  of one that is only linked (`REPLACE_PICTURE`; `ImageRect.can_replace`
     *  says whose place can be taken). Place, wrap, turn, link, title, border
     *  and width stay, the height follows the new file; its crop and its
     *  description go. One undo step. The bytes of `image` are handed over. */
    replacePicture(picture: PictureAddress, image: ImageBlob): Promise<Event>;
    /** Issue #1304 — paint a shape or a text box (`SET_SHAPE_LOOK`): its area,
     *  its outline, the space around its text, and (#1254) whether it is as
     *  high as its text. What `look` leaves out stays as the file has it;
     *  `ImageRect.look` reads it back (absent: a picture, a chart, a group,
     *  which cannot be painted). One undo step, none when it looks so. */
    setShapeLook(shape: PictureAddress, look: ShapeLookPatch): Promise<Event>;
    /** Issue #1305 — Insert > Shapes (`INSERT_SHAPE`): a new shape in front of
     *  the text, held by the paragraph of the caret (or at `at`), 5 x 2.5 cm
     *  unless told otherwise, and selected. Enter on it (`splitParagraph`)
     *  gives it a text. Refused in a note, a text box and a table inside a
     *  table. */
    insertShape(
        shape: ShapePreset,
        widthEmu?: number,
        heightEmu?: number,
        at?: LogicalPos,
    ): Promise<Event>;
    /** Issue #947 — what a chart shows: kind, title, legend, categories and
     *  numbers (a `CHART_DATA` reply; no `data` for a chart whose numbers
     *  cannot be changed, `locked` where only its looks can). A pure read. */
    getChart(chart: PictureAddress): Promise<Event>;
    /** Issue #947 — that chart shows `data` now (`SET_CHART`), and so does the
     *  workbook in the document. One undo step, none when it does already. */
    setChart(chart: PictureAddress, data: ChartData): Promise<Event>;
    /** Issue #947 — Insert > Chart (`INSERT_CHART`): a new chart that shows
     *  `data` (a column chart without a `kind`), as large as Word's or as the
     *  place at the caret allows, with a workbook in the document that says the
     *  same. Selected then: {@link setChart} changes it. */
    insertChart(data: ChartData): Promise<Event>;
    /** Issue #898 — an equation at the caret, what `linear` (Unicode's plain
     *  form of mathematics, `⬚` an empty place) says built up in it; without
     *  it an empty one, or one of the selected words. With the caret in an
     *  equation the structure goes in there, `replace`: in place of all that
     *  is in it. */
    insertEquation(linear?: string, replace?: boolean): Promise<Event>;
    /** Issue #898 — the selected equation, or the one the caret is in, on a
     *  line of its own (`display`) or in the line of the text. */
    setEquationLayout(display: boolean, align?: EquationAlign): Promise<Event>;

    /** Issues #850 / #846 — every heading of the document in order (path,
     *  level, text, number) and every bookmark, wherever it is (`hidden`:
     *  Word's own, which a list leaves out). Resolve the
     *  `Event` and read `headings` / `bookmarks` when it is a
     *  `DOCUMENT_OUTLINE` reply; `setSelection` to a heading's
     *  `{ path, offset: 0 }` goes to it. A pure read that does not need the
     *  document laid out: ask again when
     *  `SELECTION_CHANGED.document_revision` moves. */
    getDocumentOutline(): Promise<Event>;

    /* Find and replace (issue #845). Every one takes the query and reads the
     * document as it is when it arrives; the current match is the one the
     * selection covers. */
    /** The selected words, when they are a few and in one paragraph: what a
     *  search box starts with (`FIND_SEED`). */
    getFindSeed(): Promise<Event>;
    /** How many matches there are in the whole document, which one is
     *  current, and `rows` of them from `firstRow` on (`FIND_RESULTS`). */
    find(query: FindQuery, firstRow: number, rows: number): Promise<Event>;
    /** Where the matches are on the pages `firstPage..=lastPage`
     *  (`FIND_HIGHLIGHTS`); only pages laid out already. */
    getFindHighlights(query: FindQuery, firstPage: number, lastPage: number): Promise<Event>;
    /** Select a match and bring it into view: in whatever story it is, laid
     *  out or not. */
    goToMatch(query: FindQuery, to: MatchTarget): Promise<Event>;
    /** Replace the current match; `SELECTION_CHANGED.replaced` says how many
     *  were (none when the selection is no match). The caret is then behind
     *  the new text, so `goToMatch(…, { type: 'NEXT' })` goes on. */
    replaceMatch(query: FindQuery, replacement: string): Promise<Event>;
    /** Replace every match, as one undo step. */
    replaceAllMatches(query: FindQuery, replacement: string): Promise<Event>;

    /** Issue #846 — make the selection a link to `target`, or change the
     *  link the caret touches or the selection lies in: its address when
     *  `target` is given, its display text when `text` is. A collapsed caret
     *  outside a link inserts a new one. One undo step; the caret goes to
     *  the link's end. `normalizeLinkAddress` turns what a person typed
     *  into a `target`; an address no editor opens is refused. */
    setLink(target?: LinkAddress, text?: string): Promise<Event>;
    /** Issue #846 — the link the caret touches, or every link the selection
     *  reaches, becomes plain text. */
    removeLink(): Promise<Event>;
    /** Issue #846 — what `setLink` would act on (`LINK_CONTEXT`). */
    getLinkContext(): Promise<Event>;
    /** Issue #149 — the link under a page-local device-px point, without
     *  moving the caret (`LINK_TARGET`). */
    resolveLinkAtPoint(page: number, at: Point): Promise<Event>;
    /** The place of the text nearest to such a point, without moving the caret
     *  (`HIT_RESULT`). */
    hitTestInPage(page: number, at: Point): Promise<Event>;
    /** Issues #149 / #850 / #866 / #1092 — put the caret at a bookmark or
     *  heading, whatever story it is in, and show it near the top of the view,
     *  also on a page that is not laid out yet. `select` selects what the
     *  bookmark covers. */
    goToPlace(place: DocumentPlace, select?: boolean): Promise<Event>;

    /* Tables — every method maps 1:1 onto a `Command` variant in
     * `crates/bridge/src/command.rs`. Issue #175 — `tablePath` addresses a
     * table at any depth (a nested table by its own path). Issue #484 —
     * every `col` is a GRID column of that table, not a row's cell index
     * (`PathStep` CELL steps count cells); the caret's cell in these
     * coordinates is `cellProperties().address`. */
    insertTable(at: BlockPath, rows: number, cols: number): Promise<Event>;
    /** Issue #600 — a `rows × cols` table at the ENGINE's live caret
     *  (`INSERT_TABLE_AT_CARET`), Word's placement: a caret inside a
     *  paragraph's text splits it around the table, a caret at its start
     *  puts the table above it, at its end below it; a caret in a table
     *  cell (at any depth) nests the table in that cell (#563). The table
     *  spans the text column (#754), its cells type in the insertion
     *  point's formatting (#771) and a right-to-left paragraph gives a
     *  right-to-left table (#779). No shell mirror is read, so a click
     *  followed at once by the toolbar inserts at the clicked caret. */
    insertTableAtCaret(rows: number, cols: number): Promise<Event>;
    /** Issue #860 — the colour of every page; `undefined` takes it away.
     *  Issue #938 — with `theme` it is that colour of the document's theme,
     *  whatever `color` says. */
    setPageColor(color: Color | undefined, theme?: ThemeColor): Promise<Event>;
    /** Issue #860 — the text watermark behind every page, in place of the
     *  one there is; `undefined` only takes that away. */
    setWatermark(watermark: BridgeWatermark | undefined): Promise<Event>;
    /** Issue #934 — a picture behind every page, in place of the watermark
     *  there is. `scale`: 1 is its own size; absent, it is as large as the
     *  page's margins allow. Issue #1347 — without `image` it is the picture
     *  that is there. */
    setPictureWatermark(
        image: ImageBlob | undefined,
        look: { scale?: number | undefined; washout: boolean },
    ): Promise<Event>;
    /** Issue #860 — Word's horizontal line at the caret, in place of the
     *  selection. */
    insertHorizontalLine(): Promise<Event>;
    /** Issue #1050 — the number of the page at this place of the header or
     *  footer (`withCount`: "3 of 12"), on every page of the kind the caret
     *  stands on, in place of the number that is there. */
    insertPageNumbers(
        area: HeaderFooterArea,
        place: PageNumberPlace,
        withCount: boolean,
    ): Promise<Event>;
    /** Issue #1050 — out of every header and footer. */
    removePageNumbers(): Promise<Event>;
    /** Issue #1050 — how the caret's section counts its pages: a `w:fmt`
     *  value and the first number; without one the count goes on from the
     *  section in front. Issue #1194 — with `chapter` the number of the page's
     *  chapter stands in front: "2-14". */
    setPageNumbering(format: string, startAt?: number, chapter?: CaptionChapter): Promise<Event>;
    /** Issue #1339 — how the footnotes (or the endnotes) are numbered: in the
     *  sections of the selection, or in the whole document. */
    setNoteNumbering(
        notes: 'Footnotes' | 'Endnotes',
        numbering: NoteNumbering,
        wholeDocument: boolean,
    ): Promise<Event>;
    deleteTable(path: BlockPath): Promise<Event>;
    /** Insert a row at `row` on the named `side` (Before | After).
     *  Sprint 2 (UI Edition) hotfix: the previous `(tablePath,
     *  afterRow)` shape forced callers into `row - 1` math that
     *  underflows `u32` on the wire when `row === 0`. */
    insertRow(tablePath: BlockPath, row: number, side: InsertSide): Promise<Event>;
    deleteRow(tablePath: BlockPath, row: number): Promise<Event>;
    /** Insert a column at `col` on the named `side` — same hotfix
     *  rationale as [`insertRow`]. */
    insertColumn(tablePath: BlockPath, col: number, side: InsertSide): Promise<Event>;
    deleteColumn(tablePath: BlockPath, col: number): Promise<Event>;
    mergeCells(
        tablePath: BlockPath,
        fromRow: number,
        fromCol: number,
        toRow: number,
        toCol: number,
    ): Promise<Event>;
    /** Undo a merge: the merged cell at a grid position is split into the
     *  cells it was. */
    splitCell(tablePath: BlockPath, row: number, col: number): Promise<Event>;
    /** Word's "Split Cells" (issue #1355): each cell of a rectangle of the
     *  grid into columns and rows, joined first with `merge_first`. */
    splitCells(tablePath: BlockPath, split: CellSplit): Promise<Event>;
    setCellShading(
        tablePath: BlockPath,
        row: number,
        col: number,
        color: Color | undefined,
    ): Promise<Event>;
    setCellBorders(
        tablePath: BlockPath,
        row: number,
        col: number,
        borders: BridgeCellBorders,
    ): Promise<Event>;
    /** Issue #79 — patch table-level properties (`<w:tblPr>`) of the
     *  table at `tablePath` (any depth, #175); `undefined` fields are left
     *  as is.
     *  Replies `SelectionChanged` (its `cell_properties.table_bidi_visual`
     *  carries the new RTL state). */
    setTableProperties(tablePath: BlockPath, patch: TablePropertiesPatch): Promise<Event>;
    /** Issue #79 — convenience: toggle `<w:bidiVisual>` (right-to-left
     *  visual column order; grid column 1 becomes the rightmost). */
    setTableBidiVisual(tablePath: BlockPath, bidiVisual: boolean): Promise<Event>;
    /** Issue #864 — read the table the selection is in (place, widths, the
     *  selected rows / columns / cells); the reply also feeds
     *  `createEditorState().tableProperties()`. */
    getTableProperties(): Promise<Event>;
    /** Issue #864 — a table style (`undefined`: "Clear"). A built-in style
     *  of Word's is defined in the document on first use. */
    applyTableStyle(tablePath: BlockPath, styleId: string | undefined): Promise<Event>;
    /** Issue #864 — the table style gallery, its built-in styles in `accent`
     *  (0 neutral, 1-6 the theme's accents; `undefined`: as the current
     *  table's style); the reply also feeds
     *  `createEditorState().tableStyleGallery()`. */
    getTableStyleGallery(accent?: number): Promise<Event>;
    /** Issue #864 — rows / grid columns `from ..= to` equally high / wide. */
    distributeTable(tablePath: BlockPath, axis: TableAxis, from: number, to: number): Promise<Event>;
    /** Issues #864 / #46 — Word's AutoFit Contents / Window / Fixed. */
    autoFitTable(tablePath: BlockPath, mode: TableAutoFit): Promise<Event>;
    /** Issue #864 — sort rows `from ..= to` by one to three columns; a table
     *  with cells merged across rows is refused. */
    sortTable(
        tablePath: BlockPath,
        from: number,
        to: number,
        keys: TableSortKey[],
        header: boolean,
    ): Promise<Event>;
    /** Issue #1064 — delete every row / column the selection touches, one
     *  undo step; the engine knows the selection. Columns are refused,
     *  `CannotTrackChange`, while Track Changes is on. */
    deleteTableSelection(axis: TableAxis): Promise<Event>;
    /** Issue #921 — sort the paragraphs the selection reaches, by one to
     *  three keys: the whole paragraph, or a field between two separators. */
    sortParagraphs(
        keys: ParagraphSortKey[],
        separator: TextSeparator,
        header: boolean,
    ): Promise<Event>;
    /** Issue #1240 — the selected paragraphs, or the rows of the table they
     *  are in, go past what stands above (`up`) or below them. */
    moveParagraphs(up: boolean): Promise<Event>;
    /** Issue #921 — how many paragraphs the selection reaches and how many
     *  fields they have; answers `TEXT_FIELDS`. */
    getTextFields(other?: string): Promise<Event>;
    /** Issue #920 — make the selected text a table of `columns` columns, its
     *  fields cut at `separator`; the table is selected afterwards. */
    convertTextToTable(separator: TextSeparator, columns: number): Promise<Event>;
    /** Issue #920 — make the selected rows text, with only the caret in the
     *  table all of them; `separator` stands between the cells of a row. */
    convertTableToText(separator: TextSeparator): Promise<Event>;
    /** Issue #1356 — cut the innermost table above its first selected row: two
     *  tables with an empty paragraph between them, the caret in it. At the
     *  first row the paragraph comes above the table. */
    splitTable(): Promise<Event>;

    /* Layout authoring (Sprint 2 UI Edition — shipped with the
     * matching Rust bridge additions in `crates/bridge/src/command.rs`
     * + handlers in `crates/engine-wasm/src/lib.rs`). */
    /** Lay the section containing `at` out in `count` columns (1 – 45),
     *  `gutterPt` apart. Issue #705 — `options.cols` gives the columns
     *  their own widths instead, `options.separator` draws Word's "Line
     *  between". Columns the section already has change nothing (#812). */
    setColumns(
        at: LogicalPos,
        count: number,
        gutterPt: number,
        options?: ColumnOptions,
    ): Promise<Event>;
    setColumnsAtCaret(
        count: number,
        gutterPt?: number,
        options?: ColumnOptions,
    ): Promise<Event>;
    /** Issue #75 — Word's Ctrl+Enter: insert a manual page break
     *  (`<w:br w:type="page"/>`), replacing any selection; the text behind it
     *  starts a new paragraph on the next page (issue #1041). Without `at`
     *  the engine puts it at its own caret. In an open header or footer it
     *  only starts a line (issue #1302). Rejected with `Event::Error` inside
     *  a table cell, a note and a text box. */
    insertPageBreak(at?: LogicalPos): Promise<Event>;
    /** Issue #871 — Word's Ctrl+Shift+Enter: the text behind the caret goes
     *  on in the next column (`<w:br w:type="column"/>`). Rejected like
     *  `insertPageBreak`. */
    insertColumnBreak(): Promise<Event>;
    /** Issue #1077 — Word's Breaks > Text Wrapping: the text behind the caret
     *  goes on below the pictures and shapes beside its line
     *  (`<w:br w:type="textWrapping" w:clear="all"/>`). Goes wherever
     *  Shift+Enter goes, table cells and headers too. */
    insertTextWrappingBreak(): Promise<Event>;
    /** Phase 3 (#40) — insert a REAL section break (splits the caret
     *  paragraph into two sections; the following section begins per
     *  `kind`). Distinct from `insertPageBreak`, which inserts a manual
     *  page break (Word's Ctrl+Enter) inside the current section. The
     *  engine rejects table-cell carets with
     *  `Event::Error` — the Breaks menu disables those entries. */
    insertSectionBreak(kind: SectionBreakKind, at?: LogicalPos): Promise<Event>;
    /** Phase 3 (#39) — enter header/footer editing for the section that
     *  owns `page` (0-based). The engine guarantees the section owns a
     *  private part (materialize/fork on enter) and re-roots the
     *  selection into the story; `state.editingStory()` flips truthy. */
    enterHeaderFooter(page: number, area: HeaderFooterArea): Promise<Event>;
    /** Phase 3 (#39) — leave header/footer editing; the stashed body
     *  selection is restored (clamped). Issue #80: also leaves a
     *  footnote / endnote story. */
    exitHeaderFooter(): Promise<Event>;
    /** Issue #133 — from the note reference at the caret into its note, and
     *  from a note back behind its reference. */
    goToNote(): Promise<Event>;
    /** Issue #1340 — footnotes become endnotes and endnotes footnotes, where
     *  their references stand: the open note or the one at the caret
     *  (`This`), all of one kind, or `All` of both. */
    convertNotes(notes: NotesToConvert): Promise<Event>;
    /** Issue #70 — Word's "Link to Previous" for the ACTIVE story's
     *  slot: `false` forks a private copy owned by the story's
     *  section; `true` clears the slot so it inherits again
     *  (Event::Error on the first section). Story-scoped. */
    setHeaderFooterLink(linked: boolean): Promise<Event>;
    /** Issue #74 — `<w:titlePg/>` on the covering section (the active
     *  story's when one is open, else the caret's). */
    setTitlePage(enabled: boolean): Promise<Event>;
    /** Issue #74 — document-wide `<w:evenAndOddHeaders/>`. */
    setEvenOddHeaders(enabled: boolean): Promise<Event>;
    /** Issue #43 — author a PAGE / NUMPAGES / DATE field at the caret
     *  (body or story; rejected inside table cells). */
    insertField(kind: FieldKind, at?: LogicalPos): Promise<Event>;
    /** Issue #77 — F9: re-resolve every field (body + every header /
     *  footer part) and stamp the live values into the document as ONE
     *  undo step. PAGE / NUMPAGES read a full pagination; DATE / TIME /
     *  FILENAME / AUTHOR read the shell-injected environment. A document
     *  whose fields are all current is left untouched. */
    updateFields(): Promise<Event>;
    /** Issue #77 — Alt+F9: paint `{ INSTRUCTION }` codes in place of
     *  results. Pure display state; `state.fieldCodeView()` mirrors it. */
    setFieldCodeView(enabled: boolean): Promise<Event>;
    /** Issue #1261 — paint the formatting marks (spaces, tabs, paragraph ends,
     *  breaks) on the pages, or stop. `names` is what the lines of the breaks
     *  say. Issue #910 — hidden text shows with them, over a dotted line, and
     *  with `hiddenText` without them. The screen's alone: no document, copy or
     *  export has any of it, and a new engine has to be told again. */
    setFormattingMarks(
        enabled: boolean,
        names: FormattingMarkNames,
        hiddenText?: boolean,
    ): Promise<Event>;
    /** Issue #77 — replace the code of the field the caret addresses
     *  (`state.fieldAtCaret()`); the cached result stays until the next
     *  update (Word parity). `at` defaults to the live caret; pass
     *  `fieldAtCaret().end` to address a field explicitly. */
    setFieldInstruction(instruction: string, at?: LogicalPos): Promise<Event>;
    /** Issue #81 — insert a Table of Contents at the caret (a paragraph of
     *  the body or, issue #1147, of a table cell; the engine rejects header /
     *  footer / note stories and carets inside an existing TOC with
     *  `Event::Error`). The entries are generated immediately from the
     *  document's headings with live page numbers; `updateFields()` (F9)
     *  regenerates them. Unset switches take Word's defaults
     *  (`TOC \o "1-3" \h \z \u`). */
    insertToc(switches?: Partial<TocSwitches>, at?: LogicalPos): Promise<Event>;
    /** Issue #866 — mark the selection (or the place of the caret) as the
     *  bookmark `name`; one of that name moves here. */
    addBookmark(name: string): Promise<Event>;
    /** Issue #866 — delete a bookmark; its text stays. */
    deleteBookmark(name: string): Promise<Event>;
    /** Issue #866 — what a caption made now would stand beside, and the
     *  number each label in use takes there; replies `CAPTION_CONTEXT`.
     *  `picture`: beside that picture instead of what is selected.
     *  `chapter`: counted in chapters that begin with a heading of this
     *  level, whose number the reply says too. */
    getCaptionContext(picture?: LogicalPos, chapter?: number): Promise<Event>;
    /** Issue #866 — Word's Insert Caption: a `Caption` paragraph with the
     *  label, its next number (a `SEQ` field) and the text. */
    insertCaption(caption: CaptionOptions): Promise<Event>;
    /** Issue #866 — a table of figures at the caret: the captions of one
     *  label with their pages. `updateFields()` (F9) rebuilds it. */
    insertTableOfFigures(label: string, withNumber?: boolean): Promise<Event>;
    /** Issue #866 — the headings, numbered items, captions and notes a
     *  cross-reference can name; the bookmarks are in {@link getDocumentOutline}. */
    getReferenceTargets(): Promise<Event>;
    /** Issue #866 — a cross-reference over the selection: `content` of a
     *  bookmark, or of a target of {@link getReferenceTargets}. */
    insertReference(
        to: { bookmark: string } | { at: LogicalPos },
        content: ReferenceContent,
        link?: boolean,
    ): Promise<Event>;
    /** Issue #80 — author a footnote referenced at the caret (body
     *  paragraphs only; the engine rejects table cells and story
     *  carets with `Event::Error`). The engine splices the reference,
     *  renumbers every later marker and ENTERS the new note, so
     *  `state.editingStory()?.area` becomes `'Footnote'`;
     *  `exitHeaderFooter()` returns to the body after the reference. */
    insertFootnote(at?: LogicalPos): Promise<Event>;
    /** Issue #80 — endnote twin of `insertFootnote`; endnotes collect
     *  at section / document end per `<w:endnotePr><w:pos>`. */
    insertEndnote(at?: LogicalPos): Promise<Event>;
    /** Issue #83 — insert a floating text box anchored at the caret
     *  (body paragraphs only; the engine rejects table cells and story
     *  carets with `Event::Error`). Extent in EMU (914400 per inch),
     *  default 2" × 1". The box gets Word's "Draw Text Box" defaults
     *  (white fill, 0.75 pt outline, square wrap) and the engine ENTERS
     *  its story, so `state.editingStory()?.area` becomes `'TextBox'`;
     *  a click outside the box or `exitHeaderFooter()` returns to the
     *  body. */
    insertTextBox(widthEmu?: number, heightEmu?: number, at?: LogicalPos): Promise<Event>;
    /** `edges`: the ones the command is about (issue #657); the others stay
     *  every paragraph's own. Without it: the four sides, and the line
     *  between paragraphs when `borders` has one. */
    setParagraphBorders(
        borders: BridgeCellBorders,
        range?: LogicalRange,
        edges?: BorderEdges,
    ): Promise<Event>;
    clearParagraphBorders(range?: LogicalRange): Promise<Event>;

    /* Lists (Sprint 5 UI Edition). `Off` clears `list_item` on every
     * paragraph the range spans; `Bullet` / `Number` run the engine's
     * idempotent `numbering.xml` synthesis (Sprint 13 #12). */
    toggleList(kind: ListKind, range?: LogicalRange): Promise<Event>;
    /** Issue #744 — Word's "Restart at 1" (`'Restart'`) / "Continue
     *  Numbering" (`'Continue'`) on the list item at `at` (default: the
     *  caret): it and the rest of its list move to a fresh numbering
     *  instance, or join the closest previous list of the same kind.
     *  Issue #1222 — `{ StartAt: { value } }`: at any number from 0 to 32767.
     *  A request that changes nothing takes no undo step. */
    setListNumbering(mode: ListNumbering, at?: LogicalPos): Promise<Event>;
    /** Issues #1221 / #1223 — the bullet, the number format or the levels of
     *  the lists the selection reaches: a list changes whole, on the level of
     *  the item, and paragraphs in none become one. A format that is there
     *  already takes no undo step. */
    setListFormat(format: ListFormat, range?: LogicalRange): Promise<Event>;
    /** Issue #1221 — the format the caret's item has, and how the headings
     *  number themselves; answers `NUMBERING`. */
    getNumbering(): Promise<Event>;
    /** Issue #1224 — number the headings (`1`, `1.1`, `1.1.1`; with a word in
     *  front of those of the first level), or take their numbers off:
     *  `undefined`. It is the heading STYLES that change. */
    setHeadingNumbers(numbers: HeadingNumbers | undefined): Promise<Event>;

    /* Paragraph formatting (Sprint 6 UI Edition). Units are points. */
    /** The indents of the selected paragraphs; a side left out stays what each
     *  of them has (issue #863). A negative first line is a hanging indent. */
    setParagraphIndent(
        sides: { startPt?: number; endPt?: number; firstLinePt?: number },
        range?: LogicalRange,
    ): Promise<Event>;
    /** `formatSelection('IndentMore')` / `('IndentLess')`: each paragraph
     *  steps from its own indent. */
    increaseIndent(): Promise<Event>;
    decreaseIndent(): Promise<Event>;
    setLineSpacing(multiplier: number, range?: LogicalRange): Promise<Event>;
    /**
     * Issue #815 — the space before / after every paragraph the range
     * reaches, in pt (0 to 1584). An omitted side stays as it is; `0` is a
     * value (it holds the style's gap off).
     */
    setParagraphSpacing(
        spacing: { beforePt?: number; afterPt?: number },
        range?: LogicalRange,
    ): Promise<Event>;
    /** Issue #1214 — what the selected paragraphs show of the settings of the
     *  Paragraph dialog, and what their styles would give them; answers
     *  `PARAGRAPH_PROPERTIES`. */
    getParagraphProperties(): Promise<Event>;
    /** Issue #1214 — several of those settings at once, one undo step:
     *  `set` holds the new values, `from_style` the settings that go back to
     *  the style. What the patch does not name stays as it is. */
    setParagraphProperties(
        patch: { set?: ParagraphValues; from_style?: ParagraphSetting[] },
        range?: LogicalRange,
    ): Promise<Event>;
    /** Issue #1215 — divide words at the ends of the lines, in the whole
     *  document, or not. */
    setAutoHyphenation(on: boolean): Promise<Event>;
    setParagraphShading(color: Color | undefined, range?: LogicalRange): Promise<Event>;
    /**
     * Sprint 11 (#13) — replace `<w:pPr><w:tabs>` on every paragraph
     * the range spans. Dispatch ONCE on `pointerup` after a Ruler
     * drag — never on `pointermove` — so one user gesture produces
     * exactly one undo entry.
     */
    setTabStops(stops: BridgeTabStop[], range?: LogicalRange): Promise<Event>;

    /* Review (Sprint 7 UI Edition). `toggleTrackChanges` flips the
     * engine's recording flag (Sprint 14 #14); the live state rides
     * back on `SELECTION_CHANGED.is_tracking_changes`. */
    toggleTrackChanges(enabled: boolean): Promise<Event>;
    /**
     * Sprint 14 (#14) — stamp `author` + `date` on every subsequent
     * tracked revision. Empty `date` leaves the engine's stored
     * date untouched so the worker can stamp `Date.now()` per
     * mutation; empty `author` keeps the prior value (default
     * `"You"`).
     */
    setReviewIdentity(author: string, date: string): Promise<Event>;
    /** Issue #1322 — whether the engine says what the caret meets
     *  (`ANNOUNCEMENT` with `spoken` parts). An engine starts without it, also
     *  after a recovery. `passed`: forward, the letter or word gone over is
     *  said, as on a Mac, not the one the caret then stands at. */
    setCaretReading(on: boolean, passed: boolean): Promise<Event>;
    /** Issue #85 — `Command::Snapshot`: the versioned engine snapshot
     *  (`engine::snapshot` envelope: document + styles + stories + undo
     *  window + selection + layout config). Read-only; resolves with the
     *  `SNAPSHOT` event (or `ERROR`). */
    snapshot(): Promise<Event>;
    /** Accept one tracked change. Issue #304 — pass the snapshot row's
     *  `revision_id` and it alone addresses the revision (the outer of
     *  two wrappers over one range included; a stale id is a no-op);
     *  without it the `(block, start, end)` range does. Either half of a
     *  tracked move resolves the whole move. */
    acceptRevision(
        block: number,
        start: number,
        end: number,
        revisionId?: number,
    ): Promise<Event>;
    /** Reject one tracked change — addressed like `acceptRevision`. */
    rejectRevision(
        block: number,
        start: number,
        end: number,
        revisionId?: number,
    ): Promise<Event>;
    /** Issue #262 — accept every tracked change of the document in ONE
     *  engine command (one undo step; paragraph-mark revisions merge
     *  paragraphs). */
    acceptAllRevisions(): Promise<Event>;
    /** Issue #262 — reject every tracked change in one engine command. */
    rejectAllRevisions(): Promise<Event>;
    /** Issues #47 / #67 — how the page shows tracked changes: with every
     *  mark, or clean, or as it was. A view, never a change of the document;
     *  `state.markupView()` mirrors it. */
    setMarkupView(view: MarkupView): Promise<Event>;
    /** Selects a tracked change and brings it into view, in whatever story
     *  it is; a view that hides the changes gives way to All Markup. */
    goToChange(to: ChangeTarget): Promise<Event>;
    /** Accepts (or rejects) the tracked changes the selection touches, or the
     *  one the caret is in; with `changes` those records (`revision_id`s)
     *  instead, wherever they are. One undo step. */
    resolveSelectedChanges(accept: boolean, changes?: number[]): Promise<Event>;
    insertComment(
        text: string,
        author: string,
        range?: LogicalRange,
    ): Promise<Event>;
    deleteComment(id: number): Promise<Event>;
    resolveComment(id: number, resolved: boolean): Promise<Event>;
    /**
     * Issue #27 — append a threaded reply to the comment with
     * `parentId`. The engine anchors the reply on the parent's range
     * and mints the new sequential id; an unknown parent returns
     * `Event::Error`. Deleting the parent cascades over its replies.
     */
    replyToComment(
        parentId: number,
        text: string,
        author: string,
    ): Promise<Event>;
    /** Issue #1180 — replaces the text of a comment or a reply, one
     *  paragraph per line; author, date, place and thread stay. One undo
     *  step, none when it says that already. */
    editComment(id: number, text: string): Promise<Event>;

    /* Styles (Sprint 12 #11). Dispatches `APPLY_STYLE` — the engine
     * sets `<w:pStyle>` and cascades the style's `<w:pPr>`; the text
     * takes the style (#747: direct character formatting covering most
     * of a paragraph goes) and a Word built-in id the document lacks
     * (`Heading1`, `Title`, …) is materialized from Word's definition
     * (#785). `range` omitted = the engine's live selection (#748).
     * `STYLE_PRESETS` only feeds the menu's preview. */
    applyStyle(styleId: ParagraphStyleId, range?: LogicalRange): Promise<Event>;
    /** Issue #801 — put the selected text in a CHARACTER style (`<w:rStyle>`,
     *  an id of `createEditorState().characterStyleGallery()`), or, with
     *  `undefined`, in none. Its direct formatting stays; with only a caret
     *  the style is what is typed next. `range` omitted = the engine's live
     *  selection. */
    applyCharacterStyle(styleId: string | undefined, range?: LogicalRange): Promise<Event>;
    /** Issue #21 — mutate an existing style DEFINITION (assignment is
     *  `applyStyle`); the engine re-cascades every dependent paragraph
     *  and regenerates styles.xml on the next save. Issue #801 — a
     *  character style's too (it has no paragraph properties). Issue #1300 —
     *  a base that is based on the style itself is refused, and so is a name
     *  that is taken (`StyleNameTaken`). */
    modifyStyle(styleId: ParagraphStyleId, properties: BridgeStyleProperties): Promise<Event>;
    /** Issue #1300 — deletes a style of the user's own (`own` in its row of the
     *  gallery): its text and the styles based on it go to the one it was based
     *  on. */
    deleteStyle(styleId: string): Promise<Event>;
    /** Issue #1348 — what a paragraph or character style says, what it has from
     *  the styles it is based on included (`STYLE_PROPERTIES`): what the dialog
     *  that edits it opens with. Read-only. */
    getStyleProperties(styleId: string): Promise<Event>;
    /** Issue #1298 — a style made from the formatting of the selection (a bare
     *  caret: its paragraph, for a character style its word), which is put into
     *  it. `basedOn` omitted = the style the text is in, `next` omitted = the
     *  style itself. A name it cannot have is an `ERROR` of the kind
     *  `StyleNameInvalid` or `StyleNameTaken`. */
    newStyle(style: {
        name: string;
        kind: StyleKind;
        basedOn?: string;
        next?: string;
    }): Promise<Event>;
    /** Issue #1299 — the style takes the look of the selection; all text in it
     *  follows, and the selection is put into it. */
    updateStyle(styleId: string): Promise<Event>;
    /** Issue #658 — the styles a style menu lists, in order
     *  (`GET_STYLE_GALLERY` → `STYLE_GALLERY`): the document's own, quick
     *  styles first, hidden ones left out, plus the latent Word built-ins
     *  it does not define; paragraph and (issue #801) character styles.
     *  Read-only; the reply also feeds `createEditorState().styleGallery()`
     *  and `.characterStyleGallery()`. */
    getStyleGallery(): Promise<Event>;
    /** Issue #938 — the theme colours a palette offers for this document;
     *  `createThemeColors()` holds them. Read-only. */
    getThemeColors(): Promise<Event>;

    /* Page setup (Sprint 4 UI Edition). All margin units are points.
     *
     * Issue #998 — a setter with `at` changes the section there; the
     * `…AtCaret` twins, and the setters whose `at` is optional, change every
     * section the engine's selection touches (a caret: its own) in one undo
     * step. `sectionGeometry()` says how many that are and what they do not
     * agree on (`selected_sections`, `mixed`). */
    setPageMargins(
        at: LogicalPos,
        topPt: number,
        rightPt: number,
        bottomPt: number,
        leftPt: number,
    ): Promise<Event>;
    setPageMarginsAtCaret(
        topPt: number,
        rightPt: number,
        bottomPt: number,
        leftPt: number,
    ): Promise<Event>;
    /** Turn the page; its margins turn with it, as in Word (issue #974). */
    setPageOrientation(at: LogicalPos, orientation: PageOrientation): Promise<Event>;
    setPageOrientationAtCaret(orientation: PageOrientation): Promise<Event>;
    /** Issue #705 — Word's "Section direction": the columns of the section
     *  containing `at` run right to left (`'Rtl'`) or left to right. No
     *  paragraph changes direction (that is `setParagraphDirection`). */
    setSectionDirection(at: LogicalPos, direction: Direction): Promise<Event>;
    setSectionDirectionAtCaret(direction: Direction): Promise<Event>;
    /** Issue #865 — Word's Layout > Page Borders: change the lines around
     *  the page (`borders`; a field left out keeps what is there, and a
     *  line choice on a page without a border draws the box) and give them
     *  to `pages` (default: the whole document). All sides off = no border. */
    setPageBorders(
        borders: PageBordersPatch,
        pages?: PageBorderPages,
        at?: LogicalPos,
    ): Promise<Event>;
    /** Issue #865 — Word's Layout > Line Numbers for the section at `at`
     *  (default: the selected ones): `undefined` stops numbering, a field left
     *  out keeps the section's value. */
    setLineNumbering(
        numbering: LineNumberingPatch | undefined,
        at?: LogicalPos,
    ): Promise<Event>;
    /** Issue #865 — Word's "Suppress for Current Paragraph": keep the
     *  selected paragraphs out of the line numbering, or count them again. */
    suppressLineNumbers(suppress: boolean, range?: LogicalRange): Promise<Event>;
    /** Issue #865 — Word's Drop Cap for the paragraph at `at` (default: the
     *  caret's): its first letter, `lines` lines tall, dropped into the text
     *  or in the margin; kind `'None'` puts the letter back. Load a font it
     *  names first (`FontRegistry.ensureFont`). Refused where there can be
     *  none (`EditorState.dropCap()` is `undefined`) and, as
     *  `CannotTrackChange`, while Track Changes is on. */
    setDropCap(dropCap: BridgeDropCap, at?: LogicalPos): Promise<Event>;
    /** Issues #874 / #610 — everything a visit to Word's Page Setup changes,
     *  as ONE change of the document and one undo step (the setters above
     *  take one each). All of it or nothing: an `ERROR` (`OutOfRange`: the
     *  margins leave no text on the page as it will lie) changed nothing. */
    setPageSetup(at: LogicalPos, setup: PageSetupPatch): Promise<Event>;
    setPageSetupAtCaret(setup: PageSetupPatch): Promise<Event>;

    /** Issue #862 - give the content control at `at` a value: tick or clear
     *  a check box, choose the item of a list, set a date (Gregorian; the
     *  engine writes it in the control's format, language and calendar). */
    setControlValue(at: LogicalPos, value: ControlValue): Promise<Event>;

    /* I/O */
    /** Open a document byte buffer (passed zero-copy as a Transferable).
     *  Issue #339 — `.docx`, plain text and HTML are all engine-real:
     *  `opts.format` picks the format, else it is inferred from `name`
     *  (`docFormatForFileName`: `.txt` → plain text, `.html`/`.htm` → HTML,
     *  otherwise `.docx`). Plain text opens one paragraph per line (UTF-8,
     *  UTF-16 with a BOM); HTML goes through the rich-paste parser (`dir`
     *  honoured, tables kept); paragraphs without a declared direction get
     *  their first-strong one, so Arabic opens RTL.
     *  Issue #239 — `opts.initialZoom`, when given, dispatches `SET_ZOOM`
     *  before `OPEN_DOCUMENT` so a host can request a starting zoom from
     *  this one call; the engine queues it even if no `RenderPage` has
     *  run yet.
     *  Issue #221 — `opts.defaults` (page size / widow control fallbacks
     *  for a `<w:sectPr>` / paragraph OOXML never carries an element for)
     *  rides straight onto `OPEN_DOCUMENT.defaults`; omitted, it falls
     *  back to the `<EngineProvider documentDefaults={...}>` host default
     *  (`useDocumentDefaults()`), and omitted there too, the wire field is
     *  left out entirely — `format_docx::read_docx`'s unchanged A4 /
     *  widow-control-ON behaviour. */
    /** Issues #345 / #582 — `opts.password` opens an encrypted `.docx` or
     *  `.doc`: without it such a file answers `ERROR { kind:
     *  'EncryptedDocument' }`, with a wrong one `kind: 'WrongPassword'`.
     *  `bytes` is TRANSFERRED to the worker — keep the source (`File`) to
     *  retry with a password. A save writes the file with it again (#445).
     *
     *  Issue #496 — `opts.repair` opens what can be read of a `.docx` that was
     *  refused as damaged (`kind: 'DocumentUnreadable'`); `openWarnings()` then
     *  says what is missing. Only when the user asked for it, and with another
     *  `name`: what it saves is not the damaged file. */
    openDocument(
        bytes: Uint8Array,
        name?: string,
        opts?: {
            initialZoom?: number;
            defaults?: DocumentDefaults;
            format?: DocFormat;
            password?: string;
            repair?: boolean;
        },
    ): Promise<Event>;
    saveDocument(format: DocFormat): Promise<Event>;
    saveDocx(): Promise<Event>;
    /** `A1b` / `A2u` / `X3`, or `Ua1` — issue #360: the tagged,
     *  accessible PDF/UA-1 export (on a PDF/A-2u base; `A2u` itself stays
     *  untagged). Issue #849 — `Plain` promises no conformance: what a print
     *  uses, because the inks of a CMYK picture go to the printer as they are
     *  (the other profiles say how they look in sRGB). What an export left out
     *  is `createEditorState().lastExportNotes()` (issue #190). Issue #937 —
     *  `pageBackground: false` leaves the page colour out, as a print does;
     *  without it the PDF looks like the screen. */
    exportPdf(conformance: PdfConformance, opts?: { pageBackground?: boolean }): Promise<Event>;
    /** `SaveDocument { format: 'html' }` — `crates/format-html` (Sprint 9). */
    exportHtml(): Promise<Event>;
    /** `SaveDocument { format: 'plain_text' }` — `DocumentTree::to_plain_text`. */
    exportPlainText(): Promise<Event>;
    /** Issue #445 — Word's "Encrypt with Password": the next save writes the
     *  file with this password, without one (or with an empty one) a file
     *  everybody can read. Answers `DOCUMENT_PASSWORD`, mirrored as
     *  `createEditorState().filePassword()`; an `ERROR` (`OutOfRange`: more
     *  than 255 characters) changed nothing. */
    setDocumentPassword(password?: string): Promise<Event>;
    /** Issue #447 — Word's "Stop Protection": the document takes edits again,
     *  and a save writes it without the restriction. Answers
     *  `SELECTION_CHANGED`; an `ERROR` changed nothing (`WrongPassword`: it has
     *  a password, and this is not it). */
    stopProtection(password?: string): Promise<Event>;
    /** Issue #1343 — Word's "Restrict Editing": from now on the document takes
     *  only what `mode` allows, here and in the saved file. With a password it
     *  takes the password to end that. The undo history ends here. Answers
     *  `SELECTION_CHANGED`. */
    protectDocument(mode: ProtectionMode, password?: string): Promise<Event>;
    /** Issue #338 — back to the seeded empty document: selection, undo
     *  history, comments, revisions, media, the retained `.docx` source
     *  package and the document name are cleared (fonts, zoom and the
     *  review identity survive). Answers `SELECTION_CHANGED`; the worker
     *  then broadcasts the accessibility delta + `PAINTED` and pins the
     *  next event-log snapshot as the new document's base.
     *  Issue #399 — File > New is this call: `opts.defaults` (else the
     *  host's `<EngineProvider documentDefaults={...}>`) sets the new
     *  document's page size and widow control, as it does for a file that
     *  names neither; without both it is A4, as always. It asks nothing:
     *  the caller decides about unsaved changes first
     *  (`EngineClientLike.hasUnsavedChanges`). */
    closeDocument(opts?: { defaults?: DocumentDefaults }): Promise<Event>;

    /* Go to page */
    /** Issue #850 — the caret to the first line of page `page` (1-based, the
     *  page's position in the document, whatever number is printed on it),
     *  and that page scrolled into view from its top. A page not laid out
     *  yet is laid out first. A page the document does not have answers
     *  `ERROR { kind: 'OutOfRange' }` and moves nothing; the document is laid
     *  out completely then, so `createEditorState().pageCount()` says how many
     *  pages there are. */
    goToPage(page: number): Promise<Event>;

    /* Clipboard */
    /** Issue #57 — `{ includeDocx: false }` skips the engine's `.docx`
     *  fragment ZIP build (`docx_fragment` comes back empty); omitted ⇒
     *  the full payload. */
    getSelectionAsClipboard(opts?: { includeDocx?: boolean }): Promise<Event>;
    pastePlain(text: string): Promise<Event>;
    /** `media`: pictures `html` shows and does not hold (issue #1125). */
    pasteHtml(html: string, media?: PastedPicture[]): Promise<Event>;

    /* Escape hatch — for commands not yet covered above. Issue #338 — typed
     * over LIVE commands only: a command the engine merely stubs does not
     * type-check here either. */
    raw(cmd: LiveCommand, transfer?: Transferable[]): Promise<Event>;
}

function build(engine: EngineHandle, documentDefaults?: DocumentDefaults): EditorCommands {
    const dispatch = (cmd: Command, transfer: Transferable[] = []) =>
        engine.dispatch(cmd, transfer);

    /* Issue #1112 - other paper moves every line of the document: the caret
       one was looking at stays in the window. */
    const setPaper = async (cmd: Command): Promise<Event> => {
        const keep = holdCaret(engine);
        const evt = await dispatch(cmd);
        keep?.();
        return evt;
    };

    /* `undefined` range (never `null` — tsify renders `Option<T>` as
     * `T | undefined`) makes the ENGINE resolve its authoritative live
     * selection, so a stale UI mirror can never misbind formatting. The
     * cast bridges the wasm-pack d.ts until it regenerates with
     * `range: LogicalRange | undefined`. */
    const fmt = (patch: Partial<TextAttrsPatch>, range?: LogicalRange) =>
        dispatch({
            type: 'APPLY_FORMATTING',
            range: range as LogicalRange,
            attrs: { ...emptyPatch(), ...patch },
        });
    /* Issues #359 / #420 — an omitted slot stays off the wire (the engine
     * reads it as `Both`, Word's ribbon), so older engines see the exact
     * patch they always did. */
    const slotted = (patch: Partial<TextAttrsPatch>, slot?: FontSlot): Partial<TextAttrsPatch> =>
        slot === undefined ? patch : { ...patch, font_slot: slot };
    const slotPatch = (slot: FontSlot, format: SlotFormatPatch): Partial<TextAttrsPatch> => {
        const patch: Partial<TextAttrsPatch> = { font_slot: slot };
        if (format.fontFamily !== undefined) patch.font_family = format.fontFamily;
        if (format.fontSize !== undefined) patch.font_size = format.fontSize;
        if (format.bold !== undefined) patch.bold = format.bold;
        if (format.italic !== undefined) patch.italic = format.italic;
        if (format.underline !== undefined) patch.underline = format.underline;
        if (format.strike !== undefined) patch.strike = format.strike;
        if (format.effects !== undefined) patch.effects = format.effects;
        return patch;
    };

    return {
        requestStats: () => dispatch({ type: 'REQUEST_STATS' }),
        canRetryGpuRenderer: typeof engine.retryGpuRenderer === 'function',
        retryGpuRenderer: () => engine.retryGpuRenderer?.() ?? Promise.resolve(),
        canSetRenderer: typeof engine.setRenderer === 'function',
        setRenderer: (kind) => engine.setRenderer?.(kind) ?? Promise.resolve(),
        requestPaint: (viewport, dirty) =>
            dispatch({ type: 'REQUEST_PAINT', viewport, dirty }),

        /* Issue #312 - the ONE place a user zoom is requested: a host that
           scrolls (`createZoomAnchor`) remembers what the user looks at
           before the page cards resize, and puts it back after the repaint. */
        setZoom: (scale) => {
            const answered = holdThroughZoom(engine, scale) ?? beginZoomAnchor(engine, scale);
            const reply = dispatch({ type: 'SET_ZOOM', scale });
            if (answered) void reply.then(answered, answered);
            return reply;
        },
        setDeviceScale: (scale) => dispatch({ type: 'SET_DEVICE_SCALE', scale }),
        setViewport: (rect) => dispatch({ type: 'SET_VIEWPORT', rect }),
        expandLayout: (target_y) => dispatch({ type: 'EXPAND_LAYOUT', target_y }),

        undo: () => dispatch({ type: 'UNDO' }),
        redo: () => dispatch({ type: 'REDO' }),

        insertText: (text, at) => dispatch({ type: 'INSERT_TEXT', at, text }),
        deleteRange: (range) => dispatch({ type: 'DELETE_RANGE', range }),
        replaceRange: (range, text) => dispatch({ type: 'REPLACE_RANGE', range, text }),
        deleteAtCaret: (forward, by_word = false) =>
            dispatch({ type: 'DELETE_AT_CARET', forward, by_word }),
        splitParagraph: (at) => dispatch({ type: 'SPLIT_PARAGRAPH', at }),
        /* U+2028 LINE SEPARATOR — the engine's `insert_text` splices it into
         * the paragraph's text run (no block split), and the layout engine
         * forces a line break on it (see `paragraph.rs` `soft_break_segments`). */
        /* Issue #53 — an omitted `at` goes to the wire as `undefined`
         * (= the engine's LIVE caret), not the SDK's async selection
         * mirror, so a soft break racing a caret placement stays put. */
        insertSoftBreak: (at) => dispatch({ type: 'INSERT_TEXT', at, text: '\u2028' }),

        selectAll: () => dispatch({ type: 'SELECT_ALL' }),
        setSelection: (range, caret) => dispatch({ type: 'SET_SELECTION', range, caret }),
        extendSelection: (to) => dispatch({ type: 'EXTEND_SELECTION', to, modifier: 'None' }),
        moveCaret: (direction, extend) => moveCaret(engine, direction, extend),

        applyAttrs: (patch, range) => fmt(patch, range),
        setBold: (value, range, slot) => fmt(slotted({ bold: value }, slot), range),
        setItalic: (value, range, slot) => fmt(slotted({ italic: value }, slot), range),
        setStrike: (value, range) => fmt({ strike: value }, range),
        setUnderline: (style, range) => fmt({ underline: style }, range),
        /* TextAttrsPatch.script holds a VerticalScript on the wire — the
         * field is named `script` but it carries Super/Sub/Normal. The
         * Sprint 1 (UI Edition) Super/Sub buttons hit this path with no
         * bridge change required. */
        setVerticalScript: (script, range) => fmt({ script }, range),
        setFontFamily: (font_family, range, slot) => fmt(slotted({ font_family }, slot), range),
        setFontSize: (font_size, range, slot) => fmt(slotted({ font_size }, slot), range),
        setSlotFormat: (slot, format, range) => fmt(slotPatch(slot, format), range),
        setSlotFormats: (formats) =>
            dispatch({
                type: 'APPLY_FORMATTING_PATCHES',
                patches: formats.map(([slot, format]) => ({
                    ...emptyPatch(),
                    ...slotPatch(slot, format),
                })),
            }),
        setColor: (r, g, b, a = 255, range) => fmt({ color: { r, g, b, a } }, range),
        setTextThemeColor: (color) => dispatch({ type: 'SET_TEXT_THEME_COLOR', color }),
        setHighlight: (r, g, b, a = 255, range) =>
            fmt({ bg_color: { r, g, b, a } }, range),
        setCaps: (value, range) => fmt({ caps: value }, range),
        setSmallCaps: (value, range) => fmt({ small_caps: value }, range),
        toggleFormatting: (attr, underlineStyle) =>
            dispatch(
                underlineStyle === undefined
                    ? { type: 'TOGGLE_FORMATTING', attr }
                    : { type: 'TOGGLE_FORMATTING', attr, underline_style: underlineStyle },
            ),
        clearFormatting: (scope) => dispatch({ type: 'CLEAR_FORMATTING', scope }),
        copyFormatting: () => dispatch({ type: 'COPY_FORMATTING' }),
        pasteFormatting: () => dispatch({ type: 'PASTE_FORMATTING' }),
        changeCase: (to) => dispatch({ type: 'CHANGE_CASE', to }),
        formatSelection: (op) => dispatch({ type: 'FORMAT_SELECTION', op }),

        setParagraphAlign: (align, range) =>
            dispatch({
                type: 'SET_PARAGRAPH_ALIGN',
                ...over(range),
                align,
            }),
        setParagraphDirection: (direction, range) =>
            dispatch({
                type: 'SET_PARAGRAPH_DIRECTION',
                ...over(range),
                direction,
            }),

        insertImage: (image, at, fit = PICTURE_FIT) =>
            dispatch({ type: 'INSERT_IMAGE', at, image, fit }, [
                image.bytes.buffer as ArrayBuffer,
            ]),
        insertImageAtCaret: async (image, fit) => {
            const insert = insertPictures('bytes' in image ? [image] : image, fit);
            if (!insert) throw new Error('no picture to insert');
            return dispatch(insert.command, insert.transfer);
        },
        resizeImage: (path, at, widthEmu, heightEmu, story) =>
            dispatch({
                type: 'RESIZE_IMAGE',
                path,
                at,
                width_emu: widthEmu,
                height_emu: heightEmu,
                story: story ?? [],
            }),
        moveImage: (path, at, offsetHEmu, offsetVEmu, story) =>
            dispatch({
                type: 'MOVE_IMAGE',
                path,
                at,
                offset_h_emu: offsetHEmu,
                offset_v_emu: offsetVEmu,
                story: story ?? [],
            }),
        setImageWrap: (path, at, wrap, story) =>
            dispatch({ type: 'SET_IMAGE_WRAP', path, at, wrap, story: story ?? [] }),
        getImageRects: () => dispatch({ type: 'GET_IMAGE_RECTS' }),
        setImageFraming: (picture, framing, frame) =>
            dispatch({
                type: 'SET_IMAGE_FRAMING',
                path: picture.path,
                at: picture.at,
                framing,
                ...(frame?.size === undefined ? {} : { size: frame.size }),
                ...(frame?.offset === undefined ? {} : { offset: frame.offset }),
                story: picture.story ?? [],
            }),
        getPictureDetails: (picture, data = false) =>
            dispatch({
                type: 'GET_PICTURE_DETAILS',
                path: picture.path,
                at: picture.at,
                data,
                story: picture.story ?? [],
            }),
        setImageAltText: (picture, text, decorative = false) =>
            dispatch({
                type: 'SET_IMAGE_ALT_TEXT',
                path: picture.path,
                at: picture.at,
                text,
                decorative,
                story: picture.story ?? [],
            }),
        replacePicture: (picture, image) =>
            dispatch(
                {
                    type: 'REPLACE_PICTURE',
                    path: picture.path,
                    at: picture.at,
                    image,
                    story: picture.story ?? [],
                },
                [image.bytes.buffer as ArrayBuffer],
            ),
        setShapeLook: (shape, look) =>
            dispatch({
                type: 'SET_SHAPE_LOOK',
                path: shape.path,
                at: shape.at,
                look,
                story: shape.story ?? [],
            }),
        insertShape: (shape, widthEmu = 1_800_000, heightEmu = 900_000, at) =>
            dispatch({
                type: 'INSERT_SHAPE',
                ...placed(at),
                shape,
                width_emu: widthEmu,
                height_emu: heightEmu,
            }),
        getChart: (chart) =>
            dispatch({
                type: 'GET_CHART',
                path: chart.path,
                at: chart.at,
                story: chart.story ?? [],
            }),
        setChart: (chart, data) =>
            dispatch({
                type: 'SET_CHART',
                path: chart.path,
                at: chart.at,
                data,
                story: chart.story ?? [],
            }),
        insertChart: (data) => dispatch({ type: 'INSERT_CHART', data }),
        insertEquation: (linear = '', replace = false) =>
            dispatch({ type: 'INSERT_EQUATION', linear, replace }),
        setEquationLayout: (display, align = 'CenterGroup') =>
            dispatch({ type: 'SET_EQUATION_LAYOUT', display, align }),
        getDocumentOutline: () => dispatch({ type: 'GET_DOCUMENT_OUTLINE' }),
        setLink: (target, text) =>
            dispatch({
                type: 'SET_LINK',
                ...(target === undefined ? {} : { target }),
                ...(text === undefined ? {} : { text }),
            }),
        removeLink: () => dispatch({ type: 'REMOVE_LINK' }),
        getLinkContext: () => dispatch({ type: 'GET_LINK_CONTEXT' }),
        resolveLinkAtPoint: (page, at) => dispatch({ type: 'RESOLVE_LINK_AT_POINT', page, at }),
        hitTestInPage: (page, at) => dispatch({ type: 'HIT_TEST_IN_PAGE', page, at }),
        goToPlace: (place, select) => goToPlace(engine, place, select),

        getFindSeed: () => dispatch({ type: 'GET_FIND_SEED' }),
        find: (query, first_row, rows) => dispatch({ type: 'FIND', query, first_row, rows }),
        getFindHighlights: (query, first_page, last_page) =>
            dispatch({ type: 'GET_FIND_HIGHLIGHTS', query, first_page, last_page }),
        goToMatch: (query, to) => dispatch({ type: 'GO_TO_MATCH', query, to }),
        replaceMatch: (query, replacement) =>
            dispatch({ type: 'REPLACE_MATCH', query, replacement }),
        replaceAllMatches: (query, replacement) =>
            dispatch({ type: 'REPLACE_ALL_MATCHES', query, replacement }),

        insertTable: (at, rows, cols) =>
            dispatch({ type: 'INSERT_TABLE', at, rows, cols }),
        insertTableAtCaret: (rows, cols) =>
            dispatch({ type: 'INSERT_TABLE_AT_CARET', rows, cols }),
        setPageColor: (color, theme) =>
            dispatch(
                theme
                    ? { type: 'SET_PAGE_COLOR', color, theme }
                    : { type: 'SET_PAGE_COLOR', color },
            ),
        setWatermark: (watermark) =>
            dispatch({ type: 'SET_WATERMARK', watermark }),
        setPictureWatermark: (image, { scale, washout }) =>
            dispatch(
                {
                    type: 'SET_PICTURE_WATERMARK',
                    washout,
                    ...(image && { image }),
                    ...(scale === undefined ? {} : { scale }),
                },
                image && [image.bytes.buffer as ArrayBuffer],
            ),
        insertHorizontalLine: () => dispatch({ type: 'INSERT_HORIZONTAL_LINE' }),
        insertPageNumbers: (area, place, with_count) =>
            dispatch({ type: 'INSERT_PAGE_NUMBERS', area, place, with_count }),
        removePageNumbers: () => dispatch({ type: 'REMOVE_PAGE_NUMBERS' }),
        setPageNumbering: (format, start_at, chapter) =>
            dispatch({
                type: 'SET_PAGE_NUMBERING',
                format,
                start_at,
                ...(chapter && { chapter }),
            }),
        setNoteNumbering: (notes, numbering, whole_document) =>
            dispatch({
                type: 'SET_NOTE_NUMBERING',
                endnotes: notes === 'Endnotes',
                numbering,
                whole_document,
            }),
        deleteTable: (path) => dispatch({ type: 'DELETE_TABLE', path }),
        insertRow: (table_path, row, side) =>
            dispatch({ type: 'INSERT_ROW', table_path, row, side }),
        deleteRow: (table_path, row) =>
            dispatch({ type: 'DELETE_ROW', table_path, row }),
        insertColumn: (table_path, col, side) =>
            dispatch({ type: 'INSERT_COLUMN', table_path, col, side }),
        deleteColumn: (table_path, col) =>
            dispatch({ type: 'DELETE_COLUMN', table_path, col }),
        mergeCells: (table_path, from_row, from_col, to_row, to_col) =>
            dispatch({
                type: 'MERGE_CELLS',
                table_path,
                from_row,
                from_col,
                to_row,
                to_col,
            }),
        splitCell: (table_path, row, col) =>
            dispatch({ type: 'SPLIT_CELL', table_path, row, col }),
        splitCells: (table_path, split) =>
            dispatch({ type: 'SPLIT_CELLS', table_path, ...split }),
        setCellShading: (table_path, row, col, color) =>
            dispatch({
                type: 'SET_CELL_SHADING',
                table_path,
                row,
                col,
                color,
            }),
        setCellBorders: (table_path, row, col, borders) =>
            dispatch({
                type: 'SET_CELL_BORDERS',
                table_path,
                row,
                col,
                borders,
            }),
        setTableProperties: (table_path, patch) =>
            dispatch({ type: 'SET_TABLE_PROPERTIES', table_path, patch }),
        setTableBidiVisual: (table_path, bidi_visual) =>
            dispatch({
                type: 'SET_TABLE_PROPERTIES',
                table_path,
                patch: { bidi_visual },
            }),
        getTableProperties: () => dispatch({ type: 'GET_TABLE_PROPERTIES' }),
        applyTableStyle: (table_path, style_id) =>
            dispatch({
                type: 'APPLY_TABLE_STYLE',
                table_path,
                ...(style_id === undefined ? {} : { style_id }),
            }),
        getTableStyleGallery: (accent) =>
            dispatch({
                type: 'GET_TABLE_STYLE_GALLERY',
                ...(accent === undefined ? {} : { accent }),
            }),
        distributeTable: (table_path, axis, from, to) =>
            dispatch({ type: 'DISTRIBUTE_TABLE', table_path, axis, from, to }),
        autoFitTable: (table_path, mode) =>
            dispatch({ type: 'AUTO_FIT_TABLE', table_path, mode }),
        sortTable: (table_path, from, to, keys, header) =>
            dispatch({ type: 'SORT_TABLE', table_path, from, to, keys, header }),
        deleteTableSelection: (axis) => dispatch({ type: 'DELETE_TABLE_SELECTION', axis }),
        sortParagraphs: (keys, separator, header) =>
            dispatch({ type: 'SORT_PARAGRAPHS', keys, separator, header }),
        moveParagraphs: (up) => dispatch({ type: 'MOVE_PARAGRAPHS', up }),
        splitTable: () => dispatch({ type: 'SPLIT_TABLE' }),
        getTextFields: (other) =>
            dispatch({ type: 'GET_TEXT_FIELDS', ...(other === undefined ? {} : { other }) }),
        convertTextToTable: (separator, columns) =>
            dispatch({ type: 'CONVERT_TEXT_TO_TABLE', separator, columns }),
        convertTableToText: (separator) =>
            dispatch({ type: 'CONVERT_TABLE_TO_TEXT', separator }),

        setColumns: (at, count, gutter_pt, options) =>
            setPaper({ type: 'SET_COLUMNS', at, count, gutter_pt, ...options }),
        setColumnsAtCaret: (count, gutter_pt = 36, options) =>
            setPaper({
                type: 'SET_COLUMNS',
                count,
                gutter_pt,
                ...options,
            }),
        insertPageBreak: (at) =>
            dispatch({ type: 'INSERT_PAGE_BREAK', ...placed(at) }),
        insertColumnBreak: () => dispatch({ type: 'INSERT_COLUMN_BREAK' }),
        insertTextWrappingBreak: () => dispatch({ type: 'INSERT_TEXT_WRAPPING_BREAK' }),
        insertSectionBreak: (kind, at) =>
            dispatch({
                type: 'INSERT_SECTION_BREAK',
                ...placed(at),
                kind,
            }),
        enterHeaderFooter: (page, area) =>
            dispatch({ type: 'ENTER_HEADER_FOOTER', page, area }),
        exitHeaderFooter: () => dispatch({ type: 'EXIT_HEADER_FOOTER' }),
        goToNote: () => dispatch({ type: 'GO_TO_NOTE' }),
        convertNotes: (notes) => dispatch({ type: 'CONVERT_NOTES', notes }),
        setHeaderFooterLink: (linked) =>
            dispatch({ type: 'SET_HEADER_FOOTER_LINK', linked }),
        setTitlePage: (enabled) => dispatch({ type: 'SET_TITLE_PAGE', enabled }),
        setEvenOddHeaders: (enabled) =>
            dispatch({ type: 'SET_EVEN_ODD_HEADERS', enabled }),
        insertField: (kind, at) =>
            dispatch({
                type: 'INSERT_FIELD',
                ...placed(at),
                kind,
            }),
        updateFields: () => dispatch({ type: 'UPDATE_FIELDS' }),
        setFieldCodeView: (enabled) =>
            dispatch({ type: 'SET_FIELD_CODE_VIEW', enabled }),
        setFormattingMarks: (enabled, names, hiddenText = false) =>
            dispatch({
                type: 'SET_FORMATTING_MARKS',
                enabled,
                names,
                hidden_text: hiddenText,
            }),
        setFieldInstruction: (instruction, at) =>
            dispatch({
                type: 'SET_FIELD_INSTRUCTION',
                ...placed(at),
                instruction,
            }),
        insertToc: (switches, at) =>
            dispatch({
                type: 'INSERT_TOC',
                ...placed(at),
                switches: { ...DEFAULT_TOC_SWITCHES, ...switches },
            }),
        addBookmark: (name) => dispatch({ type: 'ADD_BOOKMARK', name }),
        deleteBookmark: (name) => dispatch({ type: 'DELETE_BOOKMARK', name }),
        getCaptionContext: (picture, chapter) =>
            dispatch({ type: 'GET_CAPTION_CONTEXT', picture, chapter }),
        insertTableOfFigures: (label, withNumber = true) =>
            dispatch({ type: 'INSERT_TABLE_OF_FIGURES', label, with_number: withNumber }),
        getReferenceTargets: () => dispatch({ type: 'GET_REFERENCE_TARGETS' }),
        insertReference: (to, content, link = true) =>
            dispatch({
                type: 'INSERT_REFERENCE',
                bookmark: 'bookmark' in to ? to.bookmark : undefined,
                at: 'at' in to ? to.at : undefined,
                content,
                link,
            }),
        insertCaption: (c) =>
            dispatch({
                type: 'INSERT_CAPTION',
                label: c.label,
                text: c.text ?? '',
                number: c.number ?? 'Arabic',
                above: c.above ?? false,
                without_label: c.withoutLabel ?? false,
                picture: c.picture,
                chapter: c.chapter,
            }),
        insertFootnote: (at) =>
            dispatch({ type: 'INSERT_FOOTNOTE', ...placed(at) }),
        insertEndnote: (at) =>
            dispatch({ type: 'INSERT_ENDNOTE', ...placed(at) }),
        insertTextBox: (widthEmu = 1_828_800, heightEmu = 914_400, at) =>
            dispatch({
                type: 'INSERT_TEXT_BOX',
                ...placed(at),
                width_emu: widthEmu,
                height_emu: heightEmu,
            }),
        setParagraphBorders: (borders, range, edges) =>
            dispatch({
                type: 'SET_PARAGRAPH_BORDERS',
                ...over(range),
                borders,
                ...(edges ? { edges } : {}),
            }),
        toggleList: (kind, range) =>
            dispatch({
                type: 'TOGGLE_LIST',
                ...over(range),
                kind,
            }),
        setListNumbering: (mode, at) =>
            dispatch({
                type: 'SET_LIST_NUMBERING',
                ...placed(at),
                mode,
            }),
        setListFormat: (format, range) =>
            dispatch({
                type: 'SET_LIST_FORMAT',
                ...over(range),
                format,
            }),
        getNumbering: () => dispatch({ type: 'GET_NUMBERING' }),
        setHeadingNumbers: (numbers) =>
            dispatch({
                type: 'SET_HEADING_NUMBERS',
                ...(numbers === undefined ? {} : { numbers }),
            }),

        setParagraphIndent: ({ startPt, endPt, firstLinePt }, range) =>
            dispatch({
                type: 'SET_PARAGRAPH_INDENT',
                ...over(range),
                start_pt: startPt,
                end_pt: endPt,
                first_line_pt: firstLinePt,
            }),
        increaseIndent: () => dispatch({ type: 'FORMAT_SELECTION', op: 'IndentMore' }),
        decreaseIndent: () => dispatch({ type: 'FORMAT_SELECTION', op: 'IndentLess' }),
        setLineSpacing: (multiplier, range) =>
            dispatch({
                type: 'SET_LINE_SPACING',
                ...over(range),
                multiplier,
            }),
        setParagraphSpacing: ({ beforePt, afterPt }, range) =>
            dispatch({
                type: 'SET_PARAGRAPH_SPACING',
                ...over(range),
                before_pt: beforePt,
                after_pt: afterPt,
            }),
        getParagraphProperties: () => dispatch({ type: 'GET_PARAGRAPH_PROPERTIES' }),
        setParagraphProperties: ({ set = {}, from_style = [] }, range) =>
            dispatch({
                type: 'SET_PARAGRAPH_PROPERTIES',
                ...over(range),
                patch: { set, from_style },
            }),
        setAutoHyphenation: (on) => dispatch({ type: 'SET_AUTO_HYPHENATION', on }),
        setParagraphShading: (color, range) =>
            dispatch({
                type: 'SET_PARAGRAPH_SHADING',
                ...over(range),
                color,
            }),
        setTabStops: (stops, range) =>
            dispatch({
                type: 'SET_TAB_STOPS',
                ...over(range),
                stops,
            }),

        toggleTrackChanges: (enabled) =>
            dispatch({ type: 'TOGGLE_TRACK_CHANGES', enabled }),
        setReviewIdentity: (author, date) =>
            dispatch({ type: 'SET_REVIEW_IDENTITY', author, date }),
        setCaretReading: (on, passed) => dispatch({ type: 'SET_CARET_READING', on, passed }),
        snapshot: () => dispatch({ type: 'SNAPSHOT', seq: undefined }),
        /* Issue #304 — `revision_id` is omitted, never `undefined`, when
           absent (`exactOptionalPropertyTypes`). */
        acceptRevision: (block, start, end, revisionId) =>
            dispatch({
                type: 'ACCEPT_REVISION',
                block,
                start,
                end,
                ...(revisionId === undefined ? {} : { revision_id: revisionId }),
            }),
        rejectRevision: (block, start, end, revisionId) =>
            dispatch({
                type: 'REJECT_REVISION',
                block,
                start,
                end,
                ...(revisionId === undefined ? {} : { revision_id: revisionId }),
            }),
        acceptAllRevisions: () => dispatch({ type: 'ACCEPT_ALL_REVISIONS' }),
        rejectAllRevisions: () => dispatch({ type: 'REJECT_ALL_REVISIONS' }),
        setMarkupView: (view) => dispatch({ type: 'SET_MARKUP_VIEW', view }),
        goToChange: (to) => dispatch({ type: 'GO_TO_CHANGE', to }),
        resolveSelectedChanges: (accept, changes) =>
            dispatch({
                type: 'RESOLVE_SELECTED_CHANGES',
                accept,
                ...(changes === undefined ? {} : { changes }),
            }),
        insertComment: (text, author, range) =>
            dispatch({
                type: 'INSERT_COMMENT',
                ...over(range),
                text,
                author,
            }),
        deleteComment: (id) => dispatch({ type: 'DELETE_COMMENT', id }),
        resolveComment: (id, resolved) =>
            dispatch({ type: 'RESOLVE_COMMENT', id, resolved }),
        replyToComment: (parentId, text, author) =>
            dispatch({
                type: 'REPLY_TO_COMMENT',
                parent_id: parentId,
                text,
                author,
            }),
        editComment: (id, text) => dispatch({ type: 'EDIT_COMMENT', id, text }),
        /* Issue #748 — no explicit range: the ENGINE binds its live
           selection (never the mirror, which lags a keystroke). */
        applyStyle: (styleId, range) =>
            dispatch({
                type: 'APPLY_STYLE',
                range,
                style_id: styleId,
            }),
        applyCharacterStyle: (styleId, range) =>
            dispatch({ type: 'APPLY_CHARACTER_STYLE', range, style_id: styleId }),
        modifyStyle: (styleId, properties) =>
            dispatch({ type: 'MODIFY_STYLE', style_id: styleId, properties }),
        deleteStyle: (styleId) => dispatch({ type: 'DELETE_STYLE', style_id: styleId }),
        getStyleProperties: (styleId) =>
            dispatch({ type: 'GET_STYLE_PROPERTIES', style_id: styleId }),
        newStyle: ({ name, kind, basedOn, next }) =>
            dispatch({
                type: 'NEW_STYLE',
                name,
                kind,
                ...(basedOn === undefined ? {} : { based_on: basedOn }),
                ...(next === undefined ? {} : { next }),
            }),
        updateStyle: (styleId) => dispatch({ type: 'UPDATE_STYLE', style_id: styleId }),
        getStyleGallery: () => dispatch({ type: 'GET_STYLE_GALLERY' }),
        getThemeColors: () => dispatch({ type: 'GET_THEME_COLORS' }),

        setPageMargins: (at, top_pt, right_pt, bottom_pt, left_pt) =>
            setPaper({
                type: 'SET_PAGE_MARGINS',
                at,
                top_pt,
                right_pt,
                bottom_pt,
                left_pt,
            }),
        setPageMarginsAtCaret: (top_pt, right_pt, bottom_pt, left_pt) =>
            setPaper({
                type: 'SET_PAGE_MARGINS',
                top_pt,
                right_pt,
                bottom_pt,
                left_pt,
            }),
        setPageOrientation: (at, orientation) =>
            setPaper({ type: 'SET_PAGE_ORIENTATION', at, orientation }),
        setPageOrientationAtCaret: (orientation) =>
            setPaper({ type: 'SET_PAGE_ORIENTATION', orientation }),
        setSectionDirection: (at, direction) =>
            dispatch({ type: 'SET_SECTION_DIRECTION', at, direction }),
        setSectionDirectionAtCaret: (direction) =>
            dispatch({ type: 'SET_SECTION_DIRECTION', direction }),
        setPageBorders: (borders, pages = 'WholeDocument', at) =>
            dispatch({
                type: 'SET_PAGE_BORDERS',
                ...placed(at),
                borders,
                pages,
            }),
        setLineNumbering: (numbering, at) =>
            dispatch({
                type: 'SET_LINE_NUMBERING',
                ...placed(at),
                ...(numbering === undefined ? {} : { numbering }),
            }),
        suppressLineNumbers: (suppress, range) =>
            dispatch({
                type: 'SUPPRESS_LINE_NUMBERS',
                ...over(range),
                suppress,
            }),
        setDropCap: (dropCap, at) =>
            dispatch({
                type: 'SET_DROP_CAP',
                ...placed(at),
                drop_cap: dropCap,
            }),
        setPageSetup: (at, setup) => setPaper(pageSetupCommand(setup, at)),
        setPageSetupAtCaret: (setup) => setPaper(pageSetupCommand(setup)),
        setControlValue: (at, value) => dispatch({ type: 'SET_CONTROL_VALUE', at, value }),

        clearParagraphBorders: (range) =>
            dispatch({
                type: 'SET_PARAGRAPH_BORDERS',
                ...over(range),
                borders: {
                    top: undefined,
                    left: undefined,
                    bottom: undefined,
                    right: undefined,
                },
                edges: { top: true, left: true, bottom: true, right: true, between: true },
            }),

        openDocument: async (bytes, name, opts) => {
            /* Issue #239 — queued by the engine even if no `RenderPage`
               has run yet, so this is safe regardless of boot order. */
            if (opts?.initialZoom !== undefined) {
                await dispatch({ type: 'SET_ZOOM', scale: opts.initialZoom });
            }
            /* Issue #221 — an explicit `opts.defaults` wins; otherwise
               fall back to the host's `<EngineProvider documentDefaults>`
               default. Neither set ⇒ the `defaults` key is left off the
               wire object entirely (the pre-#221 shape) — `defaults` on
               `Command::OpenDocument` is `#[tsify(optional)]`, so under
               `exactOptionalPropertyTypes` the key must be OMITTED, not
               set to `undefined` (see `getSelectionAsClipboard` above for
               the same pattern with `include_docx`). */
            const defaults = opts?.defaults ?? documentDefaults;
            const format = opts?.format ?? docFormatForFileName(name);
            const open: Command = {
                type: 'OPEN_DOCUMENT',
                bytes,
                format,
                name: name ?? undefined,
                ...(defaults !== undefined ? { defaults } : {}),
                /* Issue #345 — omitted, never `undefined`, when absent. */
                ...(opts?.password !== undefined ? { password: opts.password } : {}),
                ...(opts?.repair === true ? { limits: { repair: true } } : {}),
            };
            return dispatch(open, [bytes.buffer as ArrayBuffer]);
        },
        saveDocument: (format) => dispatch({ type: 'SAVE_DOCUMENT', format }),
        saveDocx: () => dispatch({ type: 'SAVE_DOCX' }),
        exportPdf: (conformance, opts) =>
            dispatch({
                type: 'EXPORT_PDF',
                conformance,
                /* Issue #937 — omitted, never `undefined`, when not said. */
                ...(opts?.pageBackground !== undefined
                    ? { page_background: opts.pageBackground }
                    : {}),
            }),
        exportHtml: () => dispatch({ type: 'SAVE_DOCUMENT', format: 'html' }),
        exportPlainText: () =>
            dispatch({ type: 'SAVE_DOCUMENT', format: 'plain_text' }),
        setDocumentPassword: (password) =>
            dispatch({
                type: 'SET_DOCUMENT_PASSWORD',
                ...(password === undefined ? {} : { password }),
            }),
        stopProtection: (password) =>
            dispatch({
                type: 'STOP_PROTECTION',
                ...(password === undefined ? {} : { password }),
            }),
        protectDocument: (mode, password) =>
            dispatch({
                type: 'PROTECT_DOCUMENT',
                mode,
                ...(password === undefined || password === '' ? {} : { password }),
            }),
        closeDocument: async (opts) => {
            /* Issue #399 — the same precedence, and the same omitted key, as
               `openDocument`'s `defaults`. */
            const defaults = opts?.defaults ?? documentDefaults;
            const evt = await dispatch({
                type: 'CLOSE_DOCUMENT',
                ...(defaults !== undefined ? { defaults } : {}),
            });
            /* The closed document's reader warnings (issue #406) go with it,
               and so does the formatting that was copied in it (#995). */
            if (evt.type !== 'ERROR') {
                clearOpenWarnings(engine);
                formatPainterFor(engine).cancel();
            }
            return evt;
        },
        goToPage: async (page) => {
            const sentAt = performance.now();
            const evt = await dispatch({ type: 'GO_TO_PAGE', page });
            if (evt.type !== 'ERROR') revealCaretPage(engine, sentAt);
            return evt;
        },

        getSelectionAsClipboard: (opts) =>
            dispatch(
                opts?.includeDocx === undefined
                    ? { type: 'GET_SELECTION_AS_CLIPBOARD' }
                    : { type: 'GET_SELECTION_AS_CLIPBOARD', include_docx: opts.includeDocx },
            ),
        pastePlain: (text) => dispatch({ type: 'PASTE_PLAIN', text }),
        pasteHtml: (html, media) =>
            dispatch({ type: 'PASTE_HTML', html, ...(media && { media }) }),

        raw: (cmd, transfer = []) => dispatch(cmd, transfer),
    };
}

/**
 * Returns the typed command facade bound to the engine + state supplied
 * via context. A component that also reads state calls `createEditorState()`.
 */
/** Issue #81 — Word's Insert › Table of Contents defaults
 *  (`TOC \o "1-3" \h \z \u`), merged under `insertToc`'s overrides. */
export const DEFAULT_TOC_SWITCHES: TocSwitches = {
    outline_min: 1,
    outline_max: 3,
    hyperlinks: true,
    hide_in_web: true,
    use_outline_levels: true,
    page_numbers: true,
};

export function createEditorCommands(): EditorCommands {
    const engine = useEngine();
    /* Issue #221 — the host's `<EngineProvider documentDefaults={...}>`
     * fallback for `openDocument`'s `defaults` option; `undefined` outside
     * any provider, which is the common, non-error case here. */
    const documentDefaults = useDocumentDefaults();
    return build(engine, documentDefaults);
}
