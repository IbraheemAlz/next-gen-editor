/**
 * @nge/core — public barrel.
 *
 * Two halves:
 *   1. The Locked Surface — <EditorSurface>, EngineProvider — encapsulates
 *      the canvas, hidden input, hit-test math, and worker bootstrap.
 *   2. The Headless API — createEditorCommands, createEditorState — Solid
 *      primitives that expose engine commands + state to downstream UI.
 *
 * Downstream UI never imports from `crates/engine-wasm/pkg` directly.
 * @nge/core is the entire engine surface.
 *
 * Issue #340 - the SDK exposes NO globals: nothing here (or in @nge/ui)
 * assigns to `window`, reads debug URL parameters, or picks a telemetry
 * sink from the page URL. The engine handle comes from the host via
 * `<EngineProvider client={...}>` and the telemetry endpoint via its
 * `telemetryEndpoint` prop. The `window.__dispatch` / `__engineClient`
 * test hooks belong to the reference shell (`ts/src/dev-hooks.ts`) and
 * are installed only in dev / `?test=` / `VITE_NGE_DEV_HOOKS=1` builds.
 */
export { EditorSurface } from './EditorSurface';
export type { EditorSurfaceProps, EditorSurfaceHandle } from './EditorSurface';

export {
    EngineProvider,
    useEngine,
    useDocumentDefaults,
    useTelemetryEndpoint,
    useDebugSurfaces,
} from './EngineProvider';
export type { EngineProviderProps, EngineHandle } from './EngineProvider';

export {
    createEditorCommands,
    docFormatForFileName,
    DEFAULT_TOC_SWITCHES,
    STYLE_PRESETS,
    emptyPatch,
    emptyDocumentDefaults,
} from './createEditorCommands';
export type {
    CaptionOptions,
    CellSplit,
    ColumnOptions,
    EditorCommands,
    PageSetupPatch,
    ParagraphStyleId,
    PictureAddress,
    SlotFormatPatch,
} from './createEditorCommands';

export { createEditorState } from './createEditorState';
/* Issue #748 — Ctrl+Alt+1 / 2 / 3: the heading shortcut table. */
export { headingShortcut, styleShortcutLabel } from './styleShortcuts';
export type { StyleKeyEvent } from './styleShortcuts';
/* Issue #848 - the formatting shortcuts, and the keys that open a dialog. */
export {
    FORMAT_SHORTCUT_IDS,
    chordLabel,
    formatShortcut,
    formatShortcutKeys,
    formatShortcutLabel,
    onApple,
    withShortcut,
} from './formatShortcuts';
export type {
    FormatKeyEvent,
    FormatShortcutAction,
    FormatShortcutId,
    KeyChord,
} from './formatShortcuts';
/* Issue #1239 - the press that opens the menu of the page. */
export { forMenu } from './menuPress';
/* Issue #1267 - Ctrl and a Shift key turn the paragraph. */
export { DIRECTION_KEYS, DirectionKeys, withDirectionKey, writesFromTheRight } from './directionKeys';
export type { DirectionKeyEvent } from './directionKeys';
export { onUiRequest, requestUi } from './uiRequests';
export type { UiRequest } from './uiRequests';
/* Issue #1186 - whether something is in no file yet, as a signal. */
export { unsavedChangesOf } from './unsavedChanges';
export type { UnsavedChanges } from './unsavedChanges';
/* Issue #847 - the Format Painter's state. */
export { createFormatPainter, formatPainterFor } from './formatPainter';
export type { FormatPainter, PainterMode } from './formatPainter';
/* Issue #259 - what is typed while a file is being opened is for that file. */
export { nextDocumentFor } from './nextDocument';
export type { NextDocument } from './nextDocument';
/* Issue #1493 - and what is typed behind the OK of a dialog is for the text. */
export { keysBehindFor } from './keysBehind';
export type { GiveBack, KeysBehind } from './keysBehind';
/* Issue #938 - the theme colours of the document, for the palettes. */
export { createThemeColors } from './themeColors';
export { errorCommand } from './errorCommand';
export type { ErrorEventLike } from './errorCommand';
export type {
    EditorState,
    TableStyleGallery,
    CheckpointHealth,
    CanvasContextHealth,
    EditorError,
} from './createEditorState';

/* Issue #387 — keep the caret visible after keyboard navigation / typing. */
export { createCaretReveal, goToPlace, moveCaret } from './createCaretReveal';
export type { CaretRevealOptions } from './createCaretReveal';
export {
    CARET_REVEAL_MARGIN_PX,
    MAX_PAINT_SCALE,
    SCREEN_DPI_SCALE,
    deviceRatioFor,
    keepBoxVisible,
    offsetInViewport,
    revealScroll,
} from './caretReveal';
export type { ScrollView, ViewBox } from './caretReveal';
export { boxStyle } from './overlayBox';
export type { OverlayBox } from './overlayBox';

/* Issue #678 - a shortcut chord, or AltGr typing a character? */
export { openExternalLink, normalizeLinkAddress, shownAddress } from './linkAddress';
export type { TypedLinkAddress } from './linkAddress';
export { historyShortcut, shortcutChord, shortcutCode, typesAltGrCharacter } from './keyChord';
export type { ChordKeyEvent, ShortcutChord } from './keyChord';

/* Issue #162 - the header or footer a story is in, also from its text boxes. */
export { bandOf } from './storyBand';
export type { Band, StoryPlace } from './storyBand';

/* Issue #850 - the pages the document has (`pageCount()`), and which page a
 * point is on. */
export { documentPages, pageIndexAt } from './pageStack';
export type { PageCount, PageStack } from './pageStack';

/* Issue #737 - page 0's width at 100 % zoom, from the engine's page size. */
export { pageWidthAt100Css } from './pageWidth';

export { createFontRegistry, normalizeScriptDefaults, SCRIPT_KEYS } from './createFontRegistry';
export type { OnDemandFont } from './onDemandFonts';
export type { FontChoice, FontGroup } from './fontChoices';
export type { AddedFont, FontProblem, OwnFonts } from './ownFonts';
export type { OwnFace } from './ownFontStore';
export type {
    FontRegistry,
    DocumentFont,
    DocumentFonts,
    FontDescriptor,
    FontManifest,
    FontLoadState,
    FontEngine,
    FontRegistryConfig,
} from './createFontRegistry';

export { FontRegistryProvider, useFontRegistry } from './FontRegistryProvider';
export type { FontRegistryProviderProps } from './FontRegistryProvider';

/* Issue #454 - the words of the interface, in its language. */
export {
    interfaceDirection,
    interfaceLanguage,
    interfaceLocale,
    tList,
    setInterfaceLanguage,
    t,
    tEngine,
    tError,
    tn,
    tParts,
} from './i18n';
export type { InterfaceLanguage, TextValues } from './i18n';

export { createTelemetryConfig } from './createTelemetryConfig';
export type { TelemetryConfig } from './createTelemetryConfig';

export { TelemetryProvider, useTelemetryConfig } from './TelemetryProvider';
export type { TelemetryProviderProps } from './TelemetryProvider';

export type {
    EngineClientLike,
    EngineClientSnapshots,
    ChangedLook,
    ChangedObject,
    RevisionSnapshot,
    RevisionStory,
    CommentSnapshot,
    RecoveryReport,
    CheckpointStatus,
    FileSave,
    PreviousSessionInfo,
    RendererChoice,
    SessionAside,
} from './types';

export {
    recoveryNotices,
    recoveredWhole,
    recoveryDegraded,
    checkpointNotices,
    openElsewhereNotice,
    previousSessionNotice,
    rendererNotice,
} from './recovery';

/* Issue #342 — per-command metadata generated from `bridge::meta` (also
 * importable on its own as `@nge/core/command-meta`, which the worker and
 * `EngineClient` use so they never pull Solid into the worker bundle). */
export {
    COMMAND_META,
    commandMeta,
    PROTECTION_ADMITS,
    protectionAdmits,
} from './commandMeta.generated';
export { COMMAND_FACADE, FACADE_METHOD_COMMANDS } from './facadeMap';

/* Issue #449 - which controls the open document's protection would refuse
 * (`createEditorState().protectionRefusal(...)` asks `methodRefusal`). */
export { PROTECTION_MODE_PHRASE, commandRefusal, methodRefusal } from './protection';
export type { ProtectionContext, ProtectionRefusal, ProtectionRefusalKind } from './protection';
export type {
    FacadeTarget,
    FacadeMemberTarget,
    LiveCommand,
    LiveCommandType,
} from './facadeMap';
export type {
    CommandMeta,
    CommandStatus,
    CommandType,
    ProtectionClass,
    StoryPolicy,
    StubCommandType,
    PartialCommandType,
} from './commandMeta.generated';
export type { RecoveryNotice, RecoveryNoticeKind, RecoveryNoticeOptions } from './recovery';

/* Issue #485 - the writer's save report (`lastSaveNotes()`), worded. */
export {
    describeSaveNote,
    isSaveRepair,
    saveNoteCount,
    saveNoteKind,
    saveNotices,
} from './saveNotes';

/* Issue #190 - what a PDF export or a print left out (`lastExportNotes()`), worded. */
export { describeExportNote, exportNotices, isMissingFromExport } from './exportNotes';

/* Issue #616 - the pictures a paste left behind (`lastPasteNotes()`), worded. */
export {
    MAX_CLIPBOARD_MEDIA_BYTES,
    describePictureNotPasted,
    pasteNotices,
    pictureNotPastedCount,
    type LeftOutReason,
    type PictureLeftOut,
} from './pasteNotes';

/* Issue #897 - picture files: which are, reading them, inserting them. */
export {
    insertPictures,
    pastePictures,
    looksLikePicture,
    PICTURE_FIT,
    readPicture,
    readPictures,
    type PictureFiles,
} from './pictureFiles';
export { isWordFormat, WORD_FILES, wordFormatOf, type WordFormat } from './wordFiles';

/* Issue #861 - text no font here has (`FontRegistry.unavailable()`), and
   #1135 - a font that did not come (`FontRegistry.awaited()`), worded. */
export {
    awaitedFontNotice,
    describeMissingText,
    missingFontNotice,
    refusedFontNotice,
    replacedFontNotice,
} from './missingFontNotice';

/* Issue #500 - the engine's layout caches (`layoutCacheStats()`), worded. */
export {
    cacheHitRatio,
    formatCacheBytes,
    formatHitRatio,
    formatLayoutCaches,
    layoutCacheStatsFrom,
} from './layoutCaches';
export type { LayoutCacheFigures, LayoutCacheStats } from './layoutCaches';

/* Issue #406 — the reader's warning report for the open document. */
export {
    READ_WARNING_LABELS,
    openFacts,
    openIssues,
    openWarningCount,
    openWarningSummary,
    describeReadWarning,
    fileRead,
    type FileRead,
    type OpenFact,
} from './openWarnings';

export type {
    Command,
    Event,
    DocFormat,
    DocumentDefaults,
    DefaultPageSize,
    ErrorKind,
    FilePasswordState,
    ReadWarning,
    ReadWarningKind,
    SaveNote,
    SaveNoteKind,
    ExportNote,
    ExportNoteKind,
    FontRefusal,
    RefusedFont,
    PictureNotPasted,
    PictureSkipReason,
    ProtectionMode,
    PackageLimitsOverride,
    TextAttrsPatch,
    TextEffectsPatch,
    EmphasisMark,
    Ligatures,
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
    ImageFit,
    ImageBlob,
    ImageRect,
    ImageWrapMode,
    TextBoxHop,
    PictureFraming,
    PictureSize,
    PictureOffset,
    PictureDetails,
    PictureData,
    ShapeDash,
    ShapeInsets,
    ShapeLook,
    ShapeLookPatch,
    ShapePaint,
    ShapePreset,
    TextBoxFit,
    ChartData,
    ChartKind,
    ChartLegendPlace,
    ChartSeriesData,
    SelectionModifier,
    SelectionUnit,
    MoveDirection,
    BorderEdges,
    BridgeBorderStyle,
    BridgeCellBorders,
    BridgeBorderStroke,
    CellFill,
    CellTextDirection,
    CellMarginSides,
    LineDistance,
    ParagraphBordersPatch,
    ParagraphPropertiesPatch,
    ParagraphSetting,
    ParagraphSortKey,
    ParagraphValues,
    TextFieldsReport,
    TextSeparator,
    TableCellsPatch,
    TablePropertiesPatch,
    InsertSide,
    PageOrientation,
    PageSetupScope,
    SectionBreakKind,
    HeaderFooterArea,
    BridgeStoryRef,
    BridgeFieldRef,
    ControlState,
    ControlKind,
    ControlItem,
    ControlDay,
    ControlValue,
    ControlAppearance,
    EquationState,
    EquationAlign,
    BridgeHfRole,
    FieldKind,
    TocSwitches,
    ListKind,
    HeadingNumbering,
    HeadingNumbers,
    ListNumbering,
    ListFormat,
    ListFormatInUse,
    ListScheme,
    LogicalPos,
    LogicalRange,
    BlockPath,
    PathStep,
    SelectionKind,
    Rect,
    Point,
    Color,
    Script,
    TextAttrs,
    TextEffects,
    AttrsMixed,
    FontSource,
    FontSubstitution,
    MissingStyle,
    BridgeFontSources,
    BridgeSlotFormat,
    BridgeSlotFormats,
    BridgeSlotMixed,
    EngineStats,
    EngineCapabilities,
    A11yTree,
    A11yPatch,
    A11yTextBox,
    A11yListItem,
    A11yNote,
    A11yNoteKind,
    A11yLink,
    A11yNoteRef,
    A11yObjectKind,
    A11yObjectRef,
    AnnouncementPriority,
    BridgePageMarks,
    BridgePictureWatermark,
    BridgeSectionGeometry,
    SectionPart,
    BridgeColumn,
    BridgeLineNumbering,
    PageBordersPatch,
    PageBorderSides,
    PageBorderPages,
    PageVerticalAlignment,
    BorderColor,
    LineNumberingPatch,
    LineNumberRestart,
    NoteNumbering,
    NotesToConvert,
    BridgeDropCap,
    DropCapKind,
    DropCapMeasure,
    BridgeWatermark,
    PageNumberPlace,
    BridgePageMargins,
    PaperSize,
    BridgeCellProperties,
    TableCellAddress,
    BridgeTabStop,
    BridgeTabKind,
    BridgeTabLeader,
    BridgeIndent,
    BridgeParagraphSpacing,
    BridgeStyleProperties,
    StyleKind,
    BridgeSpanStylePatch,
    BridgeParaPropertiesPatch,
    RendererDowngrade,
    RendererDowngradeReason,
    CommentHighlight,
    MarkupView,
    FormattingMarkNames,
    ChangeTarget,
    ChangeBar,
    StyleGalleryEntry,
    TableAlignment,
    TableAutoFit,
    TableAxis,
    TableFrame,
    TableFrameCell,
    TableFrameRow,
    TableLine,
    TablePropertiesReport,
    TableRowHeight,
    TableSortKey,
    TableSortKind,
    TableStyleOptions,
    TableStyleSection,
    TableStyleTile,
    TableWidth,
    ThemeColor,
    ThemeSwatch,
    CellVerticalAlignment,
    StylePreview,
    StyleReport,
    StyleSilence,
    CaptionChapter,
    CaptionLabel,
    CaptionNumber,
    ReferenceContent,
    ReferenceKind,
    ReferenceTarget,
    CaptionSubject,
    OutlineHeading,
    FindQuery,
    FindRow,
    FindPageHighlights,
    MatchTarget,
    ReplaceReport,
    OutlineBookmark,
    DocumentPlace,
    LinkAddress,
    LinkDestination,
    LinkInfo,
} from './types';

/* Issue #312 - a zoom keeps the caret (or the viewport centre) where it is:
 * the host mounts `createZoomAnchor`; `cmd.setZoom` is the one trigger. */
export { createZoomAnchor, beginZoomAnchor } from './createZoomAnchor';
export type { ZoomAnchorOptions } from './createZoomAnchor';
export {
    anchoredScrollTop,
    captureAnchor,
    chooseAnchorPoint,
} from './zoomAnchor';
export type { AnchorView, PageSpan, VerticalBox, ZoomAnchor, ZoomAnchorKind } from './zoomAnchor';
