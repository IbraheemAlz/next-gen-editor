/**
 * Issue #338 / #342 — which `@nge/core` facade member exposes each engine
 * command, checked by `tsc` against the generated command metadata
 * (`commandMeta.generated.ts`, from `crates/bridge/src/meta.rs`).
 *
 * `closeDocument()` used to dispatch `CLOSE_DOCUMENT` into a `phase3_stub`
 * — a promise that always resolved to `Event::Error`, with no badge and no
 * way to tell it was unimplemented: Phantom UI at the SDK level. These two
 * maps make that state unrepresentable:
 *
 * - {@link COMMAND_FACADE} classifies EVERY `Command['type']` (a mapped
 *   type over the tsify union, so a new command does not compile until it
 *   is classified). A stub command (`StubCommandType`) can only be
 *   `'stub'`; a live command can only name a facade member or
 *   `'internal'` — never `'stub'`.
 * - {@link FACADE_METHOD_COMMANDS} lists, for EVERY facade member (a
 *   mapped type over `keyof EditorCommands`), the commands it dispatches.
 *   The element type excludes `StubCommandType`, so a facade method that
 *   dispatches a stub does not compile.
 *
 * `tools/parity` reads both (issue #342): the forward map is the matrix's
 * "facade" column, and its floor test re-checks that no facade member
 * reaches a stub and that the two maps agree.
 */
import type { Command } from './types';
import type { EditorCommands } from './createEditorCommands';
import type { StubCommandType } from './commandMeta.generated';

type CommandType = Command['type'];

/** Every command the engine actually implements (fully or partially). */
export type LiveCommandType = Exclude<CommandType, StubCommandType>;

/** A command object of a live type — what `EditorCommands.raw` accepts. */
export type LiveCommand = Exclude<Command, { type: StubCommandType }>;

/** How a command is reachable from the facade: a facade member, the shell
 *  / worker / harness only (`'internal'`), or not at all (`'stub'`). */
export type FacadeTarget<K extends CommandType> = K extends StubCommandType
    ? 'stub'
    : keyof EditorCommands | 'internal';

export const COMMAND_FACADE: { readonly [K in CommandType]: FacadeTarget<K> } = {
    /* ---- Phase 1 PoC ---------------------------------------------------- */
    PING: 'internal', // event-log exit gate (e2e) + liveness
    LOAD_FONT: 'internal', // FontRegistry → EngineHandle.loadFont
    RASTERIZE_GLYPH: 'internal', // visual-diff harness
    SHAPE_AND_RASTERIZE: 'internal', // visual-diff harness
    RENDER_PAGE: 'internal', // boot seeding + harness
    INSERT_TEXT: 'insertText',
    UNDO: 'undo',
    REDO: 'redo',
    LOAD_DOCX: 'internal', // legacy harness load
    SAVE_DOCX: 'saveDocx',
    /* ---- Phase 2 §4 ----------------------------------------------------- */
    INIT: 'stub',
    RECOVER: 'internal', // EngineClient.recover
    SNAPSHOT: 'snapshot',
    DISPOSE: 'stub',
    TICK: 'stub',
    OPEN_DOCUMENT: 'openDocument',
    SAVE_DOCUMENT: 'saveDocument',
    EXPORT_PDF: 'exportPdf',
    CLOSE_DOCUMENT: 'closeDocument',
    GO_TO_PAGE: 'goToPage',
    DELETE_RANGE: 'deleteRange',
    REPLACE_RANGE: 'replaceRange',
    APPLY_FORMATTING: 'applyAttrs',
    TOGGLE_FORMATTING: 'toggleFormatting',
    CLEAR_FORMATTING: 'clearFormatting',
    COPY_FORMATTING: 'copyFormatting',
    PASTE_FORMATTING: 'pasteFormatting',
    CHANGE_CASE: 'changeCase',
    FORMAT_SELECTION: 'formatSelection',
    SPLIT_PARAGRAPH: 'splitParagraph',
    MERGE_PARAGRAPH: 'stub',
    INSERT_IMAGE: 'insertImage',
    RESIZE_IMAGE: 'resizeImage',
    MOVE_IMAGE: 'moveImage',
    SET_IMAGE_WRAP: 'setImageWrap',
    SET_SELECTION: 'setSelection',
    EXTEND_SELECTION: 'extendSelection',
    SELECT_ALL: 'selectAll',
    MOVE_CARET: 'moveCaret',
    BEGIN_COMPOSITION: 'internal', // HiddenInput IME
    UPDATE_COMPOSITION: 'internal', // HiddenInput IME
    END_COMPOSITION: 'internal', // HiddenInput IME
    SET_VIEWPORT: 'setViewport',
    SET_ZOOM: 'setZoom',
    SET_DEVICE_SCALE: 'setDeviceScale',
    SET_LAYOUT_CONFIG: 'internal', // boot on a document opened while loading (issue #906)
    REQUEST_PAINT: 'requestPaint',
    EXPAND_LAYOUT: 'expandLayout',
    UNLOAD_FONT: 'stub',
    REQUEST_STATS: 'requestStats',
    /* ---- Phase 4 §7 ----------------------------------------------------- */
    HIT_TEST: 'internal', // pointer pipeline
    HIT_TEST_IN_PAGE: 'hitTestInPage',
    PLACE_CARET_AT_POINT: 'internal', // pointer pipeline
    EXTEND_SELECTION_TO_POINT: 'internal', // pointer pipeline
    DROP_SELECTION: 'internal', // pointer pipeline
    GET_IMAGE_RECTS: 'getImageRects',
    SELECT_WORD_AT: 'internal', // pointer pipeline (double-click)
    SELECT_PARAGRAPH_AT: 'internal', // pointer pipeline (triple-click)
    SELECT_CELL_AT: 'internal', // pointer pipeline
    SELECT_OBJECT: 'internal', // pointer and key pipeline (issue #1024)
    DELETE_AT_CARET: 'deleteAtCaret',
    REQUEST_ACCESSIBILITY_DELTA: 'internal', // worker a11y broadcast
    GET_SELECTION_AS_CLIPBOARD: 'getSelectionAsClipboard',
    PASTE_PLAIN: 'pastePlain',
    SET_PARAGRAPH_ALIGN: 'setParagraphAlign',
    SET_PARAGRAPH_DIRECTION: 'setParagraphDirection',
    PASTE_HTML: 'pasteHtml',
    /* ---- Tables / layout / stories -------------------------------------- */
    INSERT_TABLE: 'insertTable',
    INSERT_TABLE_AT_CARET: 'insertTableAtCaret',
    SET_PAGE_COLOR: 'setPageColor',
    SET_WATERMARK: 'setWatermark',
    SET_PICTURE_WATERMARK: 'setPictureWatermark',
    GET_CHART: 'getChart',
    SET_CHART: 'setChart',
    INSERT_CHART: 'insertChart',
    INSERT_HORIZONTAL_LINE: 'insertHorizontalLine',
    INSERT_PAGE_NUMBERS: 'insertPageNumbers',
    REMOVE_PAGE_NUMBERS: 'removePageNumbers',
    SET_PAGE_NUMBERING: 'setPageNumbering',
    SET_IMAGE_FRAMING: 'setImageFraming',
    GET_PICTURE_DETAILS: 'getPictureDetails',
    SET_IMAGE_ALT_TEXT: 'setImageAltText',
    SET_SHAPE_LOOK: 'setShapeLook',
    INSERT_SHAPE: 'insertShape',
    GET_TABLE_FRAMES: 'internal', // pointer pipeline
    MOVE_TABLE_LINE: 'internal', // pointer pipeline
    SELECT_TABLE_LINES: 'internal', // pointer pipeline
    INSERT_EQUATION: 'insertEquation',
    SET_EQUATION_LAYOUT: 'setEquationLayout',
    GO_TO_NOTE: 'goToNote',
    CONVERT_NOTES: 'convertNotes',
    DELETE_TABLE: 'deleteTable',
    INSERT_ROW: 'insertRow',
    DELETE_ROW: 'deleteRow',
    INSERT_COLUMN: 'insertColumn',
    DELETE_COLUMN: 'deleteColumn',
    MERGE_CELLS: 'mergeCells',
    SPLIT_CELL: 'splitCell',
    SPLIT_CELLS: 'splitCells',
    SET_CELL_SHADING: 'setCellShading',
    SET_CELL_BORDERS: 'setCellBorders',
    SET_TABLE_PROPERTIES: 'setTableProperties',
    SET_COLUMNS: 'setColumns',
    INSERT_PAGE_BREAK: 'insertPageBreak',
    INSERT_COLUMN_BREAK: 'insertColumnBreak',
    INSERT_TEXT_WRAPPING_BREAK: 'insertTextWrappingBreak',
    INSERT_SECTION_BREAK: 'insertSectionBreak',
    ENTER_HEADER_FOOTER: 'enterHeaderFooter',
    EXIT_HEADER_FOOTER: 'exitHeaderFooter',
    SET_HEADER_FOOTER_LINK: 'setHeaderFooterLink',
    SET_TITLE_PAGE: 'setTitlePage',
    SET_EVEN_ODD_HEADERS: 'setEvenOddHeaders',
    INSERT_FIELD: 'insertField',
    INSERT_FOOTNOTE: 'insertFootnote',
    INSERT_ENDNOTE: 'insertEndnote',
    INSERT_TEXT_BOX: 'insertTextBox',
    SET_RENDER_DATE: 'internal', // worker injects the host clock
    UPDATE_FIELDS: 'updateFields',
    SET_FIELD_CODE_VIEW: 'setFieldCodeView',
    SET_FORMATTING_MARKS: 'setFormattingMarks',
    SET_FIELD_INSTRUCTION: 'setFieldInstruction',
    INSERT_TOC: 'insertToc',
    ADD_BOOKMARK: 'addBookmark',
    DELETE_BOOKMARK: 'deleteBookmark',
    GET_CAPTION_CONTEXT: 'getCaptionContext',
    INSERT_CAPTION: 'insertCaption',
    INSERT_TABLE_OF_FIGURES: 'insertTableOfFigures',
    GET_REFERENCE_TARGETS: 'getReferenceTargets',
    INSERT_REFERENCE: 'insertReference',
    SET_PARAGRAPH_BORDERS: 'setParagraphBorders',
    SET_PAGE_MARGINS: 'setPageMargins',
    SET_PAGE_ORIENTATION: 'setPageOrientation',
    SET_SECTION_DIRECTION: 'setSectionDirection',
    SET_PAGE_BORDERS: 'setPageBorders',
    SET_LINE_NUMBERING: 'setLineNumbering',
    SUPPRESS_LINE_NUMBERS: 'suppressLineNumbers',
    SET_DROP_CAP: 'setDropCap',
    SET_PAGE_SETUP: 'setPageSetup',
    SET_CONTROL_VALUE: 'setControlValue',
    TOGGLE_LIST: 'toggleList',
    CHANGE_LIST_LEVEL: 'internal', // API; the Tab key reaches it engine-side through TAB_KEY (#664)
    SHIFT_LIST_INDENT: 'internal', // Tab on a list's first item, resolved engine-side from TAB_KEY (#768)
    SET_LIST_NUMBERING: 'setListNumbering',
    SET_LIST_FORMAT: 'setListFormat',
    GET_NUMBERING: 'getNumbering',
    SET_HEADING_NUMBERS: 'setHeadingNumbers',
    SET_NOTE_NUMBERING: 'setNoteNumbering',
    SET_PARAGRAPH_INDENT: 'setParagraphIndent',
    SET_LINE_SPACING: 'setLineSpacing',
    SET_PARAGRAPH_SPACING: 'setParagraphSpacing',
    SET_PARAGRAPH_SHADING: 'setParagraphShading',
    /* ---- Review --------------------------------------------------------- */
    TOGGLE_TRACK_CHANGES: 'toggleTrackChanges',
    ACCEPT_REVISION: 'acceptRevision',
    REJECT_REVISION: 'rejectRevision',
    ACCEPT_ALL_REVISIONS: 'acceptAllRevisions',
    REJECT_ALL_REVISIONS: 'rejectAllRevisions',
    INSERT_COMMENT: 'insertComment',
    DELETE_COMMENT: 'deleteComment',
    SET_TAB_STOPS: 'setTabStops',
    SET_REVIEW_IDENTITY: 'setReviewIdentity',
    APPLY_STYLE: 'applyStyle',
    APPLY_CHARACTER_STYLE: 'applyCharacterStyle',
    RESOLVE_COMMENT: 'resolveComment',
    REPLY_TO_COMMENT: 'replyToComment',
    MODIFY_STYLE: 'modifyStyle',
    SET_FONT_PRIORITY: 'internal', // FontRegistry.applyScriptDefaults (issue #472)
    SELECT_UNITS_IN_PAGE: 'internal', // pointer pipeline (double / triple press + drag, #598)
    RESTORE_SELECTION: 'internal', // event-log journal form of a resolved selection move (#708)
    TAB_KEY: 'internal', // HiddenInput Tab / Shift+Tab, resolved by the engine (#664)
    GET_STYLE_GALLERY: 'getStyleGallery',
    GET_DOCUMENT_OUTLINE: 'getDocumentOutline', // headings + bookmarks (#850 / #846)
    GET_FIND_SEED: 'getFindSeed', // find and replace (#845)
    FIND: 'find',
    GET_FIND_HIGHLIGHTS: 'getFindHighlights',
    GO_TO_MATCH: 'goToMatch',
    REPLACE_MATCH: 'replaceMatch',
    REPLACE_ALL_MATCHES: 'replaceAllMatches',
    /* ---- Links (#846 / #149) -------------------------------------------- */
    SET_LINK: 'setLink',
    REMOVE_LINK: 'removeLink',
    GET_LINK_CONTEXT: 'getLinkContext',
    RESOLVE_LINK_AT_POINT: 'resolveLinkAtPoint',
    GO_TO_PLACE: 'goToPlace',
    GET_TABLE_PROPERTIES: 'getTableProperties',
    APPLY_TABLE_STYLE: 'applyTableStyle',
    GET_TABLE_STYLE_GALLERY: 'getTableStyleGallery',
    DISTRIBUTE_TABLE: 'distributeTable',
    AUTO_FIT_TABLE: 'autoFitTable',
    SORT_TABLE: 'sortTable',
    DELETE_TABLE_SELECTION: 'deleteTableSelection',
    SORT_PARAGRAPHS: 'sortParagraphs',
    MOVE_PARAGRAPHS: 'moveParagraphs',
    SPLIT_TABLE: 'splitTable',
    GET_TEXT_FIELDS: 'getTextFields',
    EDIT_COMMENT: 'editComment',
    CONVERT_TEXT_TO_TABLE: 'convertTextToTable',
    CONVERT_TABLE_TO_TEXT: 'convertTableToText',
    /* ---- Review: views and steps (#47 / #67) ---------------------------- */
    SET_MARKUP_VIEW: 'setMarkupView',
    GO_TO_CHANGE: 'goToChange',
    RESOLVE_SELECTED_CHANGES: 'resolveSelectedChanges',
    STEP_OUT: 'internal', // key pipeline: Escape (issue #167)
    STEP_IN: 'internal', // Enter on a text box, resolved engine-side from SPLIT_PARAGRAPH (issue #167)
    /* ---- Theme colours (#938) -------------------------------------------- */
    GET_THEME_COLORS: 'getThemeColors',
    SET_TEXT_THEME_COLOR: 'setTextThemeColor',
    /* ---- The Paragraph dialog and hyphenation (#1214 / #1215) ----------- */
    GET_PARAGRAPH_PROPERTIES: 'getParagraphProperties',
    SET_PARAGRAPH_PROPERTIES: 'setParagraphProperties',
    SET_AUTO_HYPHENATION: 'setAutoHyphenation',
    /* ---- The file's password (#445) ------------------------------------- */
    SET_DOCUMENT_PASSWORD: 'setDocumentPassword',
    NEW_STYLE: 'newStyle',
    UPDATE_STYLE: 'updateStyle',
    /* ---- Restrict editing (#447 / #1343) -------------------------------- */
    STOP_PROTECTION: 'stopProtection',
    PROTECT_DOCUMENT: 'protectDocument',
    /* ---- Screen reader support (#1322) ---------------------------------- */
    SET_CARET_READING: 'setCaretReading',
    /* ---- The Font dialog (#1345) ---------------------------------------- */
    APPLY_FORMATTING_PATCHES: 'setSlotFormats',
    /* ---- Change Picture (#1237) ----------------------------------------- */
    REPLACE_PICTURE: 'replacePicture',
    GET_STYLE_PROPERTIES: 'getStyleProperties', // the dialog that edits a style (#1348)
    DELETE_STYLE: 'deleteStyle', // #1300
};

/** What a facade member dispatches: live command types, `'host'` (a host
 *  capability that sends no engine command), or `'raw'` (the typed escape
 *  hatch — any {@link LiveCommand}). */
export type FacadeMemberTarget = readonly LiveCommandType[] | 'host' | 'raw';

export const FACADE_METHOD_COMMANDS: { readonly [M in keyof EditorCommands]: FacadeMemberTarget } =
    {
        requestStats: ['REQUEST_STATS'],
        canRetryGpuRenderer: 'host',
        retryGpuRenderer: 'host',
        canSetRenderer: 'host',
        setRenderer: 'host',
        requestPaint: ['REQUEST_PAINT'],
        setZoom: ['SET_ZOOM'],
        setDeviceScale: ['SET_DEVICE_SCALE'],
        setViewport: ['SET_VIEWPORT'],
        expandLayout: ['EXPAND_LAYOUT'],
        undo: ['UNDO'],
        redo: ['REDO'],
        insertText: ['INSERT_TEXT'],
        deleteRange: ['DELETE_RANGE'],
        replaceRange: ['REPLACE_RANGE'],
        deleteAtCaret: ['DELETE_AT_CARET'],
        splitParagraph: ['SPLIT_PARAGRAPH'],
        insertSoftBreak: ['INSERT_TEXT'],
        selectAll: ['SELECT_ALL'],
        setSelection: ['SET_SELECTION'],
        extendSelection: ['EXTEND_SELECTION'],
        moveCaret: ['MOVE_CARET'],
        applyAttrs: ['APPLY_FORMATTING'],
        setBold: ['APPLY_FORMATTING'],
        setItalic: ['APPLY_FORMATTING'],
        setStrike: ['APPLY_FORMATTING'],
        setUnderline: ['APPLY_FORMATTING'],
        setVerticalScript: ['APPLY_FORMATTING'],
        setFontFamily: ['APPLY_FORMATTING'],
        setFontSize: ['APPLY_FORMATTING'],
        setSlotFormat: ['APPLY_FORMATTING'],
        setSlotFormats: ['APPLY_FORMATTING_PATCHES'],
        setColor: ['APPLY_FORMATTING'],
        setTextThemeColor: ['SET_TEXT_THEME_COLOR'],
        setHighlight: ['APPLY_FORMATTING'],
        setCaps: ['APPLY_FORMATTING'],
        setSmallCaps: ['APPLY_FORMATTING'],
        toggleFormatting: ['TOGGLE_FORMATTING'],
        clearFormatting: ['CLEAR_FORMATTING'],
        copyFormatting: ['COPY_FORMATTING'],
        pasteFormatting: ['PASTE_FORMATTING'],
        changeCase: ['CHANGE_CASE'],
        formatSelection: ['FORMAT_SELECTION'],
        setParagraphAlign: ['SET_PARAGRAPH_ALIGN'],
        setParagraphDirection: ['SET_PARAGRAPH_DIRECTION'],
        insertImage: ['INSERT_IMAGE'],
        insertImageAtCaret: ['INSERT_IMAGE'],
        resizeImage: ['RESIZE_IMAGE'],
        moveImage: ['MOVE_IMAGE'],
        setImageWrap: ['SET_IMAGE_WRAP'],
        getImageRects: ['GET_IMAGE_RECTS'],
        getDocumentOutline: ['GET_DOCUMENT_OUTLINE'],
        getFindSeed: ['GET_FIND_SEED'],
        find: ['FIND'],
        getFindHighlights: ['GET_FIND_HIGHLIGHTS'],
        goToMatch: ['GO_TO_MATCH'],
        replaceMatch: ['REPLACE_MATCH'],
        replaceAllMatches: ['REPLACE_ALL_MATCHES'],
        setLink: ['SET_LINK'],
        removeLink: ['REMOVE_LINK'],
        getLinkContext: ['GET_LINK_CONTEXT'],
        resolveLinkAtPoint: ['RESOLVE_LINK_AT_POINT'],
        hitTestInPage: ['HIT_TEST_IN_PAGE'],
        goToPlace: ['GO_TO_PLACE'],
        insertTable: ['INSERT_TABLE'],
        insertTableAtCaret: ['INSERT_TABLE_AT_CARET'],
        setPageColor: ['SET_PAGE_COLOR'],
        setWatermark: ['SET_WATERMARK'],
        setPictureWatermark: ['SET_PICTURE_WATERMARK'],
        getChart: ['GET_CHART'],
        setChart: ['SET_CHART'],
        insertChart: ['INSERT_CHART'],
        insertHorizontalLine: ['INSERT_HORIZONTAL_LINE'],
        insertPageNumbers: ['INSERT_PAGE_NUMBERS'],
        removePageNumbers: ['REMOVE_PAGE_NUMBERS'],
        setPageNumbering: ['SET_PAGE_NUMBERING'],
        setImageFraming: ['SET_IMAGE_FRAMING'],
        getPictureDetails: ['GET_PICTURE_DETAILS'],
        setImageAltText: ['SET_IMAGE_ALT_TEXT'],
        setShapeLook: ['SET_SHAPE_LOOK'],
        insertShape: ['INSERT_SHAPE'],
        insertEquation: ['INSERT_EQUATION'],
        setEquationLayout: ['SET_EQUATION_LAYOUT'],
        deleteTable: ['DELETE_TABLE'],
        insertRow: ['INSERT_ROW'],
        deleteRow: ['DELETE_ROW'],
        insertColumn: ['INSERT_COLUMN'],
        deleteColumn: ['DELETE_COLUMN'],
        mergeCells: ['MERGE_CELLS'],
        splitCell: ['SPLIT_CELL'],
        splitCells: ['SPLIT_CELLS'],
        setCellShading: ['SET_CELL_SHADING'],
        setCellBorders: ['SET_CELL_BORDERS'],
        setTableProperties: ['SET_TABLE_PROPERTIES'],
        setTableBidiVisual: ['SET_TABLE_PROPERTIES'],
        setColumns: ['SET_COLUMNS'],
        setColumnsAtCaret: ['SET_COLUMNS'],
        insertPageBreak: ['INSERT_PAGE_BREAK'],
        insertColumnBreak: ['INSERT_COLUMN_BREAK'],
        insertTextWrappingBreak: ['INSERT_TEXT_WRAPPING_BREAK'],
        insertSectionBreak: ['INSERT_SECTION_BREAK'],
        enterHeaderFooter: ['ENTER_HEADER_FOOTER'],
        exitHeaderFooter: ['EXIT_HEADER_FOOTER'],
        setHeaderFooterLink: ['SET_HEADER_FOOTER_LINK'],
        setTitlePage: ['SET_TITLE_PAGE'],
        setEvenOddHeaders: ['SET_EVEN_ODD_HEADERS'],
        insertField: ['INSERT_FIELD'],
        updateFields: ['UPDATE_FIELDS'],
        setFieldCodeView: ['SET_FIELD_CODE_VIEW'],
        setFormattingMarks: ['SET_FORMATTING_MARKS'],
        setFieldInstruction: ['SET_FIELD_INSTRUCTION'],
        insertToc: ['INSERT_TOC'],
        addBookmark: ['ADD_BOOKMARK'],
        deleteBookmark: ['DELETE_BOOKMARK'],
        getCaptionContext: ['GET_CAPTION_CONTEXT'],
        insertCaption: ['INSERT_CAPTION'],
        insertTableOfFigures: ['INSERT_TABLE_OF_FIGURES'],
        getReferenceTargets: ['GET_REFERENCE_TARGETS'],
        insertReference: ['INSERT_REFERENCE'],
        insertFootnote: ['INSERT_FOOTNOTE'],
        insertEndnote: ['INSERT_ENDNOTE'],
        insertTextBox: ['INSERT_TEXT_BOX'],
        setParagraphBorders: ['SET_PARAGRAPH_BORDERS'],
        clearParagraphBorders: ['SET_PARAGRAPH_BORDERS'],
        toggleList: ['TOGGLE_LIST'],
        setListNumbering: ['SET_LIST_NUMBERING'],
        setListFormat: ['SET_LIST_FORMAT'],
        getNumbering: ['GET_NUMBERING'],
        setHeadingNumbers: ['SET_HEADING_NUMBERS'],
        setNoteNumbering: ['SET_NOTE_NUMBERING'],
        setParagraphIndent: ['SET_PARAGRAPH_INDENT'],
        increaseIndent: ['FORMAT_SELECTION'],
        decreaseIndent: ['FORMAT_SELECTION'],
        setLineSpacing: ['SET_LINE_SPACING'],
        setParagraphSpacing: ['SET_PARAGRAPH_SPACING'],
        setParagraphShading: ['SET_PARAGRAPH_SHADING'],
        setTabStops: ['SET_TAB_STOPS'],
        toggleTrackChanges: ['TOGGLE_TRACK_CHANGES'],
        setReviewIdentity: ['SET_REVIEW_IDENTITY'],
        setCaretReading: ['SET_CARET_READING'],
        replacePicture: ['REPLACE_PICTURE'],
        getStyleProperties: ['GET_STYLE_PROPERTIES'],
        snapshot: ['SNAPSHOT'],
        acceptRevision: ['ACCEPT_REVISION'],
        rejectRevision: ['REJECT_REVISION'],
        acceptAllRevisions: ['ACCEPT_ALL_REVISIONS'],
        rejectAllRevisions: ['REJECT_ALL_REVISIONS'],
        insertComment: ['INSERT_COMMENT'],
        deleteComment: ['DELETE_COMMENT'],
        resolveComment: ['RESOLVE_COMMENT'],
        replyToComment: ['REPLY_TO_COMMENT'],
        editComment: ['EDIT_COMMENT'],
        applyStyle: ['APPLY_STYLE'],
        applyCharacterStyle: ['APPLY_CHARACTER_STYLE'],
        modifyStyle: ['MODIFY_STYLE'],
        deleteStyle: ['DELETE_STYLE'],
        getStyleGallery: ['GET_STYLE_GALLERY'],
        getThemeColors: ['GET_THEME_COLORS'],
        getTableProperties: ['GET_TABLE_PROPERTIES'],
        applyTableStyle: ['APPLY_TABLE_STYLE'],
        getTableStyleGallery: ['GET_TABLE_STYLE_GALLERY'],
        distributeTable: ['DISTRIBUTE_TABLE'],
        autoFitTable: ['AUTO_FIT_TABLE'],
        sortTable: ['SORT_TABLE'],
        deleteTableSelection: ['DELETE_TABLE_SELECTION'],
        sortParagraphs: ['SORT_PARAGRAPHS'],
        moveParagraphs: ['MOVE_PARAGRAPHS'],
        splitTable: ['SPLIT_TABLE'],
        getTextFields: ['GET_TEXT_FIELDS'],
        convertTextToTable: ['CONVERT_TEXT_TO_TABLE'],
        convertTableToText: ['CONVERT_TABLE_TO_TEXT'],
        setMarkupView: ['SET_MARKUP_VIEW'],
        goToChange: ['GO_TO_CHANGE'],
        resolveSelectedChanges: ['RESOLVE_SELECTED_CHANGES'],
        setPageMargins: ['SET_PAGE_MARGINS'],
        setPageMarginsAtCaret: ['SET_PAGE_MARGINS'],
        setPageOrientation: ['SET_PAGE_ORIENTATION'],
        setPageOrientationAtCaret: ['SET_PAGE_ORIENTATION'],
        setSectionDirection: ['SET_SECTION_DIRECTION'],
        setSectionDirectionAtCaret: ['SET_SECTION_DIRECTION'],
        setPageBorders: ['SET_PAGE_BORDERS'],
        setLineNumbering: ['SET_LINE_NUMBERING'],
        suppressLineNumbers: ['SUPPRESS_LINE_NUMBERS'],
        setDropCap: ['SET_DROP_CAP'],
        setPageSetup: ['SET_PAGE_SETUP'],
        setPageSetupAtCaret: ['SET_PAGE_SETUP'],
        setControlValue: ['SET_CONTROL_VALUE'],
        openDocument: ['SET_ZOOM', 'OPEN_DOCUMENT'],
        saveDocument: ['SAVE_DOCUMENT'],
        saveDocx: ['SAVE_DOCX'],
        exportPdf: ['EXPORT_PDF'],
        exportHtml: ['SAVE_DOCUMENT'],
        exportPlainText: ['SAVE_DOCUMENT'],
        setDocumentPassword: ['SET_DOCUMENT_PASSWORD'],
        closeDocument: ['CLOSE_DOCUMENT'],
        goToPage: ['GO_TO_PAGE'],
        getSelectionAsClipboard: ['GET_SELECTION_AS_CLIPBOARD'],
        pastePlain: ['PASTE_PLAIN'],
        pasteHtml: ['PASTE_HTML'],
        raw: 'raw',
        goToNote: ['GO_TO_NOTE'],
        convertNotes: ['CONVERT_NOTES'],
        newStyle: ['NEW_STYLE'],
        updateStyle: ['UPDATE_STYLE'],
        getParagraphProperties: ['GET_PARAGRAPH_PROPERTIES'],
        setParagraphProperties: ['SET_PARAGRAPH_PROPERTIES'],
        setAutoHyphenation: ['SET_AUTO_HYPHENATION'],
        stopProtection: ['STOP_PROTECTION'],
        protectDocument: ['PROTECT_DOCUMENT'],
    };
